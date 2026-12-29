//! Der Mixer — was pro Sample tatsächlich gerechnet wird.
//!
//! Echtzeit-Zone.
//!
//! ## Der Signalfluss, ein für alle Mal festgelegt
//!
//! ```text
//! Deck A ─┐
//!         ├─ Trim ─ 3-Band-EQ ─ Filter ─ Kanalfader ─ Crossfader ─┐
//! Deck B ─┘                                                       ├─ SUMME ─ Master ─ Soft-Clip ─ Klemme ─ cpal
//! Testton ────────────────────────────────────────────────────────┘
//! Sequenzer ──────────────────────────────────────────────────────┘
//! ```
//!
//! Der Sequenzer geht wie der Testton an EQ und Crossfader vorbei direkt in
//! die Summe: Er ist kein Deck, sondern ein eigenes Instrument, das über dem
//! Mix läuft. Sein Pegel wird getrennt geregelt.
//!
//! Die Reihenfolge ist die: Trim ganz vorn, Kanalfader hinter dem Filter.

use super::dsp::{
    Band, Echo, Glaetter, Hall, Isolator, Pegelmesser, Sinus, Sweep, db_zu_linear, klemme,
};
use super::eingang::{Mithoerer, Mithoerring};
use super::ereignisleitung::{AutomationsZiel, EreignisEmpfaenger, EreignisRouting, EreignisZiel};
use super::kanalfx::KanalFx;
use super::master::{Masterausgang, Masterkette, Mastermessung};
use super::schnitt::{Schnittspieler, SpielerSeite};
use super::sequenzer::{Herkunft, NotenDauer, NotenInstanzId, Sequenzer};
use super::{Effekttyp, MAX_STIMMEN, Stimme};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::{Deck, DeckId, DeckQuelle, DeckStreamQuelle, MAX_KANAELE, VORGABE_KANAELE};
use crate::decode::GeteilterTrack;
use crate::projekt::planung::{
    CallbackClipKind, CallbackData, CallbackEvent, CallbackEventKind, CallbackNoteMode,
};
use crate::server::XfadeSeite;

mod kanalblock;
mod liveabgriff;
mod livebudget;
/// Nur Tests: der Mischblock in Stufen zerlegt, je Stufe die Zeit.
#[cfg(test)]
pub(crate) mod zerlegung;
#[cfg(test)]
pub(crate) use livebudget::{OHR_FESTE_QUELLEN, live_grenze};
/// Die Obergrenze des gemeinsamen Livebudgets in Stimmeneinheiten. Was davon gilt, rechnet [`live_grenze`] je Block aus
/// der Zahl der wachen Kanalzüge, der Quellen des Ohrs und der Rate: bei 48 kHz 29 mit zwei wachen Kanälen, mit sechzehn
/// 12 (mit Ohr 11, mit sechzehn wachen Deck-Sequenzern und Ohr die Untergrenze 8).
pub(crate) const LIVE_VOICE_LIMIT: usize = 48;

// Nur Tests: der Rekorder, der die Zwischenwerte der Mischschleife mitschreibt. Im
// Betrieb gibt es diesen Import nicht.
#[cfg(test)]
use super::referenz::abgriff::{Abgriffstelle, Rekorder};

/// Zeitkonstante der Lautstärkerampe. 10 ms ist der übliche Wert für Fader.
const TAU_GAIN_MS: f32 = 10.0;

/// Zeitkonstante der Hüllkurve beim Ein- und Ausschalten.
const TAU_HUELLE_MS: f32 = 8.0;

/// Zeitkonstante der Frequenzgleitung. Länger als beim Gain, weil ein
/// Frequenzsprung sonst als Zwitschern hörbar wird.
const TAU_FREQUENZ_MS: f32 = 30.0;

/// Zeitkonstante des Crossfaders. Kurz — er soll sich unmittelbar anfühlen, aber
/// nicht springen.
const TAU_XFADE_MS: f32 = 2.0;

/// Zeitkonstante des Kanalfaders.
const TAU_FADER_MS: f32 = 10.0;

/// Startstellung des Kanalfaders in Dezibel.
///
/// Der Spiegel in `server/protocol.rs` liest genau diese Konstante.
pub(crate) const FADER_START_DB: f32 = -6.0;

/// Zeitkonstante des Cue-Wegs: Cue/Master-Mix und Kopfhörerpegel.
///
/// Derselbe Wert wie beim Kanalfader. Beides sind Fader, beide werden im
/// Betrieb gezogen, und ein Sprung im Kopfhörer knackt genauso wie einer auf
/// der Anlage — nur direkt am Ohr.
const TAU_CUE_MS: f32 = 10.0;

/// Startstellung des Cue/Master-Reglers: 0,0 heisst nur Cue.
///
/// Wer PFL drückt, will vorhören. Stünde der Regler in der Mitte, käme beim
/// ersten Druck ein halber Master dazu, den niemand bestellt hat.
pub(crate) const CUE_MIX_START: f32 = 0.0;

/// Startstellung des Kopfhörerpegels in Dezibel.
///
/// Dieselbe Zahl wie [`FADER_START_DB`], und aus demselben Grund: Ein Ausgang
/// startet nicht offen. Der Spiegel in `server/protocol.rs` liest genau diese
/// Konstante — zwei Stellen mit derselben Zahl laufen sonst auseinander.
pub(crate) const CUE_PEGEL_START_DB: f32 = -6.0;

/// Startstellung des Booth-Pegels in Dezibel.
///
/// Null und nicht −6 wie beim Kopfhörer. Der Booth ist kein zweiter Ausgang
/// neben dem Programm, er ist dasselbe Programm für die Kabine — und der
/// Vorgabezustand ist der, den ein Pult beim Einschalten hat: Monitor offen, Saal
/// am Summenregler.
pub(crate) const BOOTH_PEGEL_START_DB: f32 = 0.0;

/// Zeitkonstante der EQ-Bänder.
///
/// Länger als beim Crossfader: ein Kill soll satt einsetzen, aber nicht knacken.
const TAU_EQ_MS: f32 = 12.0;

/// Zeitkonstante der Blende des Isolators: wie lange der Kanalzug braucht, um
/// zwischen „Eingang bitgleich“ und „Weiche“ zu wechseln.
///
/// Dieselben zehn Millisekunden wie am Master und im Sweep (`dsp/sweep.rs`). Kürzer
/// knackt, weil Eingang und Weiche in der Phase verschieden sind (bei 1 kHz um
/// 26°); länger fühlt sich der erste Reglerzug träge an.
const TAU_EQ_BLENDE_MS: f32 = 10.0;

/// Zeitkonstante des Summenreglers. Etwas länger, er wird selten bewegt.
const TAU_MASTER_MS: f32 = 20.0;

/// Startwerte, bis die Oberfläche etwas anderes sagt.
pub(crate) const START_FREQUENZ_HZ: f32 = 440.0;
pub(crate) const START_GAIN_DB: f32 = -12.0;

/// Die obere Grenze des Testton-Pegels, in Dezibel — dieselbe, die der Handler in `server/ws.rs`
/// (`MAX_GAIN_DB`) und die Validierung des Dokuments (`test_tone_gain_db`, −60 bis 0) kennen.
/// Der Callback-Arm `TestGainDb` klemmt hier, damit ein endliches, absurd grosses Dezibel nicht
/// als Faktor ∞ den Glätter kippt.
const TEST_GAIN_DB_MAX: f32 = 0.0;

/// Die obere Grenze des Testton-Frequenzziels, in Hertz — die Nyquistfrequenz bei 48 kHz. Der
/// Handler in `server/ws.rs` lässt 20 bis 20 000 Hz zu; die Klemme im Callback-Arm `TestFrequenz`
/// hält die Differenz `ziel − aktuell` des Frequenz-Glätters klein. Der Oszillator klemmt dahinter
/// ohnehin bei 0,95 × Nyquist der Geräterate.
const TEST_FREQUENZ_HZ_MAX: f32 = 24_000.0;

/// Startlautstärke des Sequenzers.
///
/// Steht hier als Konstante und nicht als Zahl im Aufruf, weil der
/// Spiegel in `AppState` denselben Wert braucht: Zwei Stellen mit
/// derselben Zahl laufen irgendwann auseinander.
pub(crate) const SEQ_START_GAIN_DB: f32 = -6.0;

/// Bleibt erhalten, weil er der einzige Weg ist, den Audio-Pfad ohne Datei zu
/// prüfen: kommt kein Ton, liegt es dann nachweislich nicht am Decoder.
#[derive(Debug)]
struct Testton {
    sinus: Sinus,
    frequenz: Glaetter,
    gain: Glaetter,
    huelle: Glaetter,
    an: bool,
}

impl Testton {
    fn neu(abtastrate: f32) -> Self {
        Self {
            sinus: Sinus::neu(abtastrate, START_FREQUENZ_HZ),
            frequenz: Glaetter::neu(abtastrate, TAU_FREQUENZ_MS, START_FREQUENZ_HZ),
            gain: Glaetter::neu(abtastrate, TAU_GAIN_MS, db_zu_linear(START_GAIN_DB)),
            huelle: Glaetter::neu(abtastrate, TAU_HUELLE_MS, 0.0),
            an: false,
        }
    }

    fn schalte(&mut self, an: bool) {
        // Beim Einschalten aus der Stille die Phase zurücksetzen: so beginnt
        // der Ton immer bei null und nicht mitten in der Welle.
        if an && !self.an && self.huelle.wert() == 0.0 {
            self.sinus.phase_zuruecksetzen();
        }
        self.an = an;
        self.huelle.setze_ziel(if an { 1.0 } else { 0.0 });
    }

    /// Ob gerade nichts zu tun ist. Dann kann der Oszillator ganz entfallen.
    fn ruht(&self) -> bool {
        !self.an && self.huelle.ruht() && self.huelle.wert() == 0.0
    }

    /// In vollstaendiger Stille gibt es keinen alten Ton zu ueberblenden.
    /// Dort laufen die Glaetter nicht; neue Sollwerte muessen deshalb schon
    /// vor dem Einschalten gelten. Ein Ausklang behaelt seine weiche Rampe.
    fn setze_frequenz(&mut self, hz: f32) {
        if self.ruht() {
            self.frequenz.setze_sofort(hz);
        } else {
            self.frequenz.setze_ziel(hz);
        }
    }

    fn setze_gain(&mut self, gain: f32) {
        if self.ruht() {
            self.gain.setze_sofort(gain);
        } else {
            self.gain.setze_ziel(gain);
        }
    }

    #[inline]
    fn naechstes(&mut self) -> f32 {
        // Frequenz gleitet mit, damit ein Reglerzug nicht zwitschert.
        self.sinus.setze_frequenz(self.frequenz.naechstes());
        self.sinus.naechstes() * self.gain.naechstes() * self.huelle.naechstes()
    }
}

/// Was ein Block an Kanalmesswerten hergibt: Spitze und Quadratsumme je Kanal.
///
/// Ein Behälter statt vier loser Parameter an [`Mixer::messe`].
///
/// Reine Felder, kein `Vec`: Das Ding lebt auf dem Stack des Callbacks.
#[derive(Debug)]
struct Blockpegel {
    spitze: [f32; MAX_KANAELE],
    /// Quadratsumme in f64: über viele Samples driftet eine f32-Summe.
    quadrate: [f64; MAX_KANAELE],
}

impl Blockpegel {
    fn still() -> Self {
        Self {
            spitze: [0.0; MAX_KANAELE],
            quadrate: [0.0; MAX_KANAELE],
        }
    }

    /// Nimmt einen Frame eines Kanals auf.
    #[inline]
    fn nimm(&mut self, i: usize, l: f32, r: f32) {
        let spitze = l.abs().max(r.abs());
        if spitze > self.spitze[i] {
            self.spitze[i] = spitze;
        }
        self.quadrate[i] += (f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r)) * 0.5;
    }
}

/// Was ein Block an einem Summenpunkt hergibt: Spitze und Quadratsumme.
///
/// Zwei Zahlen in einem Behälter statt vier loser Parameter an [`Mixer::messe`].
#[derive(Debug, Clone, Copy)]
struct Summenpegel {
    spitze: f32,
    /// Quadratsumme in f64: über viele Samples driftet eine f32-Summe.
    quadrate: f64,
}

impl Summenpegel {
    fn still() -> Self {
        Self {
            spitze: 0.0,
            quadrate: 0.0,
        }
    }

    /// Nimmt einen Frame auf.
    #[inline]
    fn nimm(&mut self, l: f32, r: f32) {
        let spitze = l.abs().max(r.abs());
        if spitze > self.spitze {
            self.spitze = spitze;
        }
        self.quadrate += (f64::from(l) * f64::from(l) + f64::from(r) * f64::from(r)) * 0.5;
    }
}

/// Die Kreuzblende zweier Stereosignale: vom Live-Programm zur Dateivorschau, und vom gehaltenen alten Vorschauframe
/// zum neuen Spieler.
///
/// Die Endpunkte sind je eine Seite, Wort für Wort: Bei Anteil ≤ 0 kommt `von` unverändert zurück, bei Anteil ≥ 1
/// `nach`. Der [`Glaetter`] rastet exakt auf 0 und 1 ein; dazwischen liegen höchstens 18,4 ms.
#[inline]
fn kreuz(von: (f32, f32), nach: (f32, f32), anteil: f32) -> (f32, f32) {
    if anteil <= 0.0 {
        von
    } else if anteil >= 1.0 {
        nach
    } else {
        (
            von.0 + (nach.0 - von.0) * anteil,
            von.1 + (nach.1 - von.1) * anteil,
        )
    }
}

/// Ein `drop` im Audio-Thread ruft den Allokator - beim letzten `Arc` auf
/// einen Trackpuffer wie beim letzten Griff auf einen Ringbuffer. Beides
/// geht darum denselben Weg hinaus: `Mixer::befehl` gibt es zurueck, der
/// Callback schiebt es auf den Muellring, und der Steuer-Pfad laesst es
/// fallen.
///
/// Die Nutzlast wird nie gelesen, nur fallengelassen — das ist ihr ganzer
/// Zweck, und darum steht ein `allow(dead_code)` daran.
#[allow(dead_code)]
pub enum Abfall {
    Effektfolge(Box<super::Effektfolge>),
    /// Ein verdraengter Track (Deck oder Sequenzer-Clip).
    Track(GeteilterTrack),
    /// Ein verdraengtes oder wegen Generation/Epoche verworfenes
    /// Streamfenster. Seine PCM-Leihen duerfen erst im Steuerpfad fallen.
    DeckStream(Box<DeckStreamQuelle>),
    /// Der Lese-Griff eines abgeloesten Monitor-Rings.
    Mithoerring(Mithoerring),
    /// Der abgeloeste Spurspeicher des Sequenzers.
    ///
    /// Er traegt die Verzoegerungsleitungen und die Clips der alten Spuren -
    /// Haufenspeicher und `Arc`s, und beides darf im Callback nicht
    /// fallen. Deshalb faehrt er im selben Kasten zurueck, in dem der neue
    /// hereinkam.
    Spuren(Box<crate::audio::Spurspeicher>),
    /// Der abgeloeste Sequenzer eines Decks.
    ///
    /// Rund ein Megabyte Haufen und die `Arc`s aller Clips darin. Er faehrt
    /// im selben Kasten zurueck, in dem der neue hereinkam - oder allein,
    /// wenn das Deck wieder auf Tonspur steht.
    Sequenzer(Box<Sequenzer>),
    /// Fertige budgetierte Vorhördatei; Box, PCM und Brokerleihe fallen nur im Steuerpfad.
    Dateivorschau(Box<super::DateivorschauSpieler>),
    /// Eine verdrängte Clipbank der Zeitlinie.
    ZeitlinienClips(Box<super::ZeitlinienClipbank>),
    /// Der angewendete Wertesatz eines Beatgeräts.
    Geraetesatz(Box<super::geraete::GeraeteSatz>),
    /// Eine verdrängte Tafel „Klang je Muster“: rund 9 KiB je Musterplatz, fällt nur im Steuerpfad.
    KlangTafel(Box<super::geraete::KlangTafel>),
}

impl From<DeckQuelle> for Abfall {
    fn from(quelle: DeckQuelle) -> Self {
        match quelle {
            DeckQuelle::Resident(track) => Self::Track(track),
            DeckQuelle::Stream(stream) => Self::DeckStream(stream),
        }
    }
}

/// `Box<T>` ist zeigergross, ganz gleich wie schwer der Inhalt ist — ein
/// `Sequenzer` von rund einem Megabyte macht die Variante also nicht
/// groesser. Das ist der Grund, warum `Abfall::Sequenzer` nichts kostet;
/// ohne Zusicherung waere es eine Behauptung. Dieselbe Bauart wie
/// `befehl_bleibt_klein` fuer den Befehlsring.
const _: () = assert!(
    size_of::<Abfall>() <= 48,
    "Abfall ist groesser als 48 Byte - der Muellring traegt mehr je Platz"
);

/// Summiert alle Quellen zum Ausgangssignal.
#[derive(Debug)]
pub struct Mixer {
    pub(crate) ear_sources: super::ohr::quellen::SourceMeters,
    /// Die Zapfstelle der Live-Ansichten; ohne sie (Tests, Offline-Render) kostet der Abgriff nichts.
    live_abgriff: Option<Box<super::abgriff::Zapfstelle>>,
    /// Die Audioclips der globalen Zeitlinie: fest grosser Stimmenpool, Bank kommt fertig über den Ring.
    zeitlinien_clips: super::zeitlinienclips::ZeitlinienClips,
    /// Die Audioclips der Deckzeitlinien: ein Spieler je Deckadresse, beim Bau angelegt (nie im Callback).
    /// Sie klingen im Kanal ihres Decks — vor Trim, Isolator, Filter, Fader und Crossfader.
    deck_clips: Vec<super::zeitlinienclips::ZeitlinienClips>,
    dateivorschau: Option<Box<super::DateivorschauSpieler>>,
    /// Der Anteil der Dateivorschau am Ausgang, 0…1: 1, solange der Spieler Frames liefert, sonst 0.
    ///
    /// Er liegt hier und nicht im Spieler, weil er das Entfernen des Spielers überleben muss: Der priorisierte Halt
    /// und das Entfernen (`DateivorschauSetzen(None)`) treffen im selben Callbackblock ein, der Spieler ist dann schon
    /// im Abfall, bevor eine Blende in ihm einen Frame gespielt hätte. Dieselbe Bauart wie `seq_deck_anteil`. τ ist
    /// [`TAU_XFADE_MS`], dieselben zwei Millisekunden wie der Crossfader.
    vorschau_anteil: Glaetter,
    /// Der zuletzt gespielte Vorschauframe, ungeklemmt. Wo kein Spieler mehr spielt — Halt, Entfernen, Dateiende
    /// —, blendet der Anteil diesen Wert aus, statt auf `(0,0)` zu springen. Derselbe Gedanke wie
    /// `seq_deck_letzter`: der letzte Samplewert klingt beim Entfernen aus.
    vorschau_letzter: (f32, f32),
    /// Der Wechsel von einer hörbaren Vorschau zur nächsten: 0 heißt, die Vorschauquelle ist noch der gehaltene alte
    /// Frame ([`Mixer::vorschau_wechsel_start`]), 1 heißt, sie ist der neue Spieler. Wird eine Vorschau gesetzt, solange
    /// die vorige noch hörbar ist — der Normalfall, die Oberfläche hält die alte nicht an —, fährt er von 0 auf 1; sonst
    /// spränge `vorschau_letzter` im ersten Frame vom Letztwert der alten auf den ersten der neuen, mit dem Anteil auf 1.
    /// Ruhend steht er auf 1, dann geht der Spieler Wort für Wort durch.
    vorschau_wechsel: Glaetter,
    vorschau_wechsel_start: (f32, f32),
    /// Nur Tests: der Wechsel ganz aus — der Stand ohne Überblendung A→B, an dem ein Test zeigt, dass sie nötig ist.
    #[cfg(test)]
    pub(crate) vorschau_wechsel_aus: bool,
    pub(crate) aufnahme_herkunft: Option<Box<super::herkunft::HerkunftAudio>>,
    dateivorschau_rate: u32,
    decks: [Deck; MAX_KANAELE],
    /// Der Sequenzer dieses Decks, wenn es einen hat.
    ///
    /// `None` ist die Vorgabe und kostet acht Byte, sechzehn davon
    /// 128 Byte. Wer kein Deck umschaltet, zahlt nichts - und das ist der
    /// ganze Grund fuer das `Option`: Ein Sequenzer wiegt gemessen 998,2 kB
    /// bei acht Spuren und 1138,2 kB bei sechzehn
    /// (`was_ein_sequenzer_wiegt`), sechzehn feste waeren 17,78 MB.
    sequenzer_deck: [Option<Box<Sequenzer>>; MAX_KANAELE],
    /// Quellenwechsel je Kanal; der letzte Samplewert klingt beim Entfernen aus.
    seq_deck_anteil: [Glaetter; MAX_KANAELE],
    seq_deck_letzter: [[f32; 2]; MAX_KANAELE],
    seq_deck_wechsel: [Glaetter; MAX_KANAELE],
    seq_deck_wechsel_start: [[f32; 2]; MAX_KANAELE],
    /// Auf welcher Seite des Crossfaders jeder Kanal liegt.
    xfade_seite: [XfadeSeite; MAX_KANAELE],
    /// Die zuletzt gerechneten Crossfader-Gains für Seite A und B.
    ///
    /// Gemerkt, weil eine Änderung der Zuweisung dieselben Gains neu
    /// verteilen muss, ohne dass der Fader sich bewegt hat.
    letzter_xfade: (f32, f32),
    /// Platz ist für [`MAX_KANAELE`] reserviert; betreten wird in der Mischschleife nur
    /// `0..aktive_kanaele`. Ein ruhender Kanal kostet deshalb nichts — nicht einen
    /// Schleifendurchlauf, nicht einen Glätter-Schritt.
    ///
    /// Wird über [`AudioBefehl::KanaeleSetzen`] gesetzt und ist immer
    /// zwischen 1 und [`MAX_KANAELE`] — die Grenze zieht der Steuerpfad,
    /// damit der Callback nicht prüfen muss.
    aktive_kanaele: usize,
    /// Der Trim je Kanal, als fertiger Faktor und gerampt.
    ///
    /// Das erste Glied der Kette: Er wirkt vor dem Isolator, damit ein leiser Track
    /// angehoben werden kann, ohne dass der Klangregler in einen anderen Arbeitspunkt
    /// gerät.
    ///
    /// Nicht zu verwechseln mit dem Kanalfader darunter
    /// (`fader`, `AudioBefehl::DeckGainDb`): Der kann nur dämpfen, dieser
    /// hier auch anheben — und er liegt am anderen Ende der Kette.
    trim: [Glaetter; MAX_KANAELE],
    /// Der Kanalfader je Kanal, als fertiger Faktor und gerampt.
    ///
    /// Das letzte Glied des Kanalzugs: Er wirkt hinter Isolator und Filter und vor dem
    /// Crossfader.
    fader: [Glaetter; MAX_KANAELE],
    /// Crossfader-Gains je Deck. Berechnet wird die Kurve im Steuer-Pfad, hier wird nur
    /// noch gerampt.
    xfade: [Glaetter; MAX_KANAELE],
    /// Je Deck ein Isolator für links und einen für rechts. Getrennte
    /// Zustände — ein geteilter würde die Kanäle ineinander übersprechen.
    eq: [[Isolator; 2]; MAX_KANAELE],
    /// Je Deck drei gerampte Bandfaktoren.
    eq_gain: [[Glaetter; 3]; MAX_KANAELE],
    /// Je Deck die Blende des Isolators: 0 heisst, der Eingang geht bitgleich
    /// an der Weiche vorbei, 1 heisst, die Weiche liegt ganz im Signal. Sie steht auf
    /// 0, solange alle drei Bandfaktoren exakt 1,0 sind — die Vorgabe —, und fährt auf
    /// 1, sobald einer abweicht. Dieselbe Bauart wie am Master.
    eq_blende: [Glaetter; MAX_KANAELE],
    /// Je Deck ein Filter-Sweep. Er hält beide Kanäle selbst, weil seine
    /// Eckfrequenz für links und rechts dieselbe ist.
    filter: [Sweep; MAX_KANAELE],
    master: Glaetter,
    testton: Testton,
    sequenzer: Sequenzer,
    /// Der absolute Frame der Ereignisse, die gerade angewendet werden: live der Geräteframe der Ereignisleitung,
    /// offline der Frame des Renderpakets. Daraus rechnen die Metallstimmen der Beatgeräte ihre Phasen.
    ereignis_frame: u64,
    /// Ob das gemeinsame Livebudget gilt: nur im Callback, nie offline.
    live_budget: bool,
    live_klau: u64,
    /// Die Grenze dieses Blocks in Stimmeneinheiten — aus der Zahl der wachen Kanalzüge, der Quellen des Ohrs und der
    /// Rate (`livebudget::live_grenze`).
    live_grenze: usize,
    /// Die Grenze ist gesunken: Das Ende des nächsten Frames prüft die Summe auch ohne Anschlag.
    live_pruefen: bool,
    /// Ob die Grenze der gemessenen Rechenzeit folgt: nur am echten Gerät, nie in einem gerätelosen Aufbau.
    live_luft: bool,
    /// Ob schon der vorige Block über zwei Perioden brauchte. Einer allein ist ein Halt
    /// von Windows.
    live_halt: bool,
    /// Die geglättete Rechenzeit des Callbacks als Anteil seiner Periode.
    live_last: f32,
    /// So viele Stimmeneinheiten lässt die gemessene Last gerade über das Kostenmodell hinaus zu.
    live_zugabe: usize,
    /// Der Hörpegel des Studios, gerampt: der Regler am Lautsprecher. Er gilt nur dem Anteil, der in die Summe
    /// geht, und der Vorschau aus dem Studio. Ein Deck, das den Sequenzer führt, hat seinen Fader.
    seq_gain: Glaetter,
    /// Der Bass beim leisen Hören, hinter dem Hörpegel: einmal für das Studio, einmal für seine Vorschau.
    satt: super::dsp::Satt,
    satt_vorschau: super::dsp::Satt,
    /// Die Spitze des Studios vor dem Hörpegel: das Stück hinter seinen Griffen, wie es in die Datei geht, oder die Hörprobe,
    /// die gerade an seiner Stelle klingt. `None`: Niemand fragt.
    studio_spitze: Option<f32>,

    /// Der Effekt-Slot am Master: ein Slot, zwei Geräte darin.
    ///
    /// Beide rechnen immer, aber nur der gewählte bekommt Signal. Der andere
    /// klingt aus, statt beim Umschalten abgeschnitten zu werden — und wenn
    /// er ruht, wird er übersprungen.
    echo: Echo,
    hall: Hall,
    fx_typ: Effekttyp,
    /// Geglättet, weil ein Sprung am Send hörbar knackt.
    ///
    /// Der Send ist zugleich der Schalter: Auf 0 gezogen läuft die Fahne aus,
    /// statt abzureissen — genau der „Echo-Out"-Griff, für den der Effekt am
    /// Master und nicht am Deck sitzt.
    fx_send: Glaetter,
    /// Wie viel dieser Kanal in den Effekt-Slot schickt, 0…1.
    ///
    /// Der zweite Griff am selben Slot: [`Mixer::fx_send`] sagt, wie laut der Effekt
    /// ist, dieser hier, wer ihn füttert. Abgegriffen wird post-Fader und
    /// post-Crossfader — dieselbe Stelle, an der der Kanal in die Summe geht.
    deck_send: [Glaetter; MAX_KANAELE],
    /// Kanalpegel hinter dem Fader.
    deck_pegel: [Pegelmesser; MAX_KANAELE],
    deck_pegel_vor: [Pegelmesser; MAX_KANAELE],
    master_pegel: Pegelmesser,
    /// Die Master-Kette am Summenpunkt.
    ///
    /// Ein eigenes Modul und kein Dutzend loser Felder: `rendere` ist die
    /// Funktion, die jeder anfasst, der etwas am Klang aendert. Hier stehen
    /// davon zwei Zeilen.
    master_kette: Masterkette,
    master_messung: Mastermessung,
    stereo_messung: super::dsp::StereoMessung,
    cue_ausgang: Masterausgang,
    cue_messung: Mastermessung,
    booth_ausgang: Masterausgang,
    booth_messung: Mastermessung,

    /// Welche Kanäle auf den Cue-Bus gehen.
    ///
    /// Der Abgriff ist parallel und pre-Fader — genau der Punkt, an dem
    /// `deck_pegel_vor` misst. Er ist kein Kettenglied: Ein Kanal klingt auf
    /// der Anlage unverändert, ob sein PFL an ist oder nicht.
    pfl: [bool; MAX_KANAELE],
    /// Cue/Master-Mix: 0 = nur Cue, 1 = nur Master.
    ///
    /// Linear geblendet, nicht mit konstanter Leistung: Bei laufendem Deck sind Cue und
    /// Master dasselbe Signal, also korreliert, und dann gäbe konstante Leistung in
    /// der Mitte +6 dB statt +3.
    cue_mix: Glaetter,
    /// Der Kopfhörerpegel, als fertiger Faktor und gerampt.
    cue_pegel: Glaetter,
    /// Pegelanzeige des Cue-Busses, gemessen wie der Master vor der Begrenzung.
    cue_pegelmesser: Pegelmesser,
    /// Ob überhaupt ein Cue-Weg besteht.
    ///
    /// Steht hier und nicht nur im Callback, weil davon zwei Dinge
    /// abhängen: ob im Frame-Loop gerechnet wird, und ob die beiden
    /// Cue-Glätter rampen dürfen. Ohne Cue-Weg werden sie sofort gesetzt
    /// statt gerampt — eine laufende Rampe, die nie einen Schritt bekommt,
    /// hielte [`Mixer::alles_ruht`] für immer auf `false` und liesse den
    /// Callback in der Stille weiterrechnen.
    cue_aktiv: bool,
    /// Der Booth-Pegel, als fertiger Faktor und gerampt.
    ///
    /// Er sitzt hinter dem Booth-Abgriff und neben dem Summenregler, nicht
    /// dahinter: Am Club-Mixer dreht „Booth Level" die Monitore, ohne dass
    /// der Saal etwas merkt. Genau diese Unabhängigkeit ist der ganze Sinn
    /// des dritten Busses.
    booth_gain: Glaetter,
    /// Ob überhaupt ein Booth-Weg besteht.
    ///
    /// Dieselbe Rolle wie [`Mixer::cue_aktiv`] und aus demselben Grund: Ohne
    /// Weg wird der Glätter sofort gesetzt statt gerampt — eine Rampe,
    /// die nie einen Schritt bekommt, hielte [`Mixer::alles_ruht`] für immer
    /// auf `false`.
    booth_aktiv: bool,
    /// Der Abspielkopf des Schnitts. Liest vorgerechnete Blöcke und geht wie der
    /// Sequenzer direkt in die Summe - vor Crossfader, Effekt und Master.
    schnitt: Schnittspieler,
    /// Der Insert-Slot je Kanal.
    ///
    /// Sitzt im Kanalzug hinter Isolator und Filter, vor dem Pegelabgriff vor dem
    /// Fader. Umgangen per Vorgabe, und dann aendert er kein Bit.
    kanalfx: [KanalFx; MAX_KANAELE],
    effektfolgen: [super::effektfolge::KanalFolge; MAX_KANAELE],
    effektfolgen_offen: bool,
    #[cfg(test)]
    effektfolgen_suchen: u64,
    /// Das Mithoeren des Mikrofons.
    ///
    /// Liest den Monitor-Ring des Eingangs und geht wie Testton,
    /// Sequenzer und Schnitt direkt in die Summe - hinter dem
    /// Crossfader, vor Master-Kette und Effekt-Slot. Ohne Ring ruht er
    /// und kostet drei Glaetterschritte je Frame.
    mithoerer: Mithoerer,

    /// Welcher Kanal den Sequenzer als Quelle führt.
    ///
    /// `None` ist die Vorgabe und heißt: Der Beat geht auf die Summe. `Some(i)` heißt:
    /// Kanal `i` liest nicht sein Deck, sondern den Sequenzer, und der Beat läuft
    /// danach durch Trim, Isolator, Filter, Kanalfader und Crossfader dieses Kanals.
    seq_ziel: Option<u8>,
    transfer_taps: super::transfer::TransferTaps,
    transfer_stamp: [u64; MAX_KANAELE],

    /// Der Kanal, den die Blende gerade führt.
    ///
    /// Getrennt vom Sollwert, weil ein Wechsel Zeit braucht: Beim
    /// Zurückschalten auf die Summe muss der alte Kanal den Beat noch
    /// ausblenden dürfen, und ein Wechsel von Kanal 3 auf Kanal 5 geht
    /// über die Null — erst aus, dann umstellen, dann ein. Zeigen beide
    /// auf dasselbe, ist nichts im Gange.
    seq_ziel_kanal: Option<u8>,

    /// Die Blende zwischen den beiden Quellen.
    ///
    /// 0 = der Beat geht auf die Summe, 1 = er geht durch den Kanalzug. Dazwischen wird
    /// gekreuzt: Was der Kanal an Beat dazubekommt, verliert die Summe, und das Deck
    /// des Kanals verschwindet im selben Maß.
    seq_anteil: Glaetter,

    /// Der Blockweg des Kanalzugs: Felder fester Größe, beim Bau angelegt. Ein Kanal, der in einem Block weder steht
    /// noch von einem Sequenzer, einem Deckclip, einer Transferroute oder einem Ereignis berührt wird, rechnet seinen
    /// Zug Stufe für Stufe über Teilblöcke ([`kanalblock`]) — Bit für Bit wie in der Schleife.
    kanalblock: kanalblock::Kanalblock,

    /// Die Griffe, je Ort ein eigener Satz ([`super::dsp::GriffOrt`]): die Summe des Sequenzers hinter seinem
    /// Pegel und die Summe des Pults hinter dem Effekt-Slot. Der Ringspeicher entsteht beim Bau des Streams.
    griffe: [super::dsp::Griffe; 2],

    /// Schreibt die Zwischenwerte der Mischschleife mit — nur Tests.
    ///
    /// `None` ist die Vorgabe: Jeder Abgriff kostet dann im Test-Build einen
    /// Vergleich. Im Betrieb gibt es weder dieses Feld noch einen der Aufrufe; sie
    /// stehen alle hinter `cfg(test)`.
    #[cfg(test)]
    pub(crate) abgriff: Option<Box<Rekorder>>,
    #[cfg(test)]
    uebersprungen: u64,
    /// Nur Tests: das Überspringen ganz aus.
    #[cfg(test)]
    ueberspringen_aus: bool,
    /// Nur Tests: Bedingungen des Überspringens weglassen (Bit 1: das Deck, Bit 2: der Insert-Slot, Bit 4: die Rampen, Bit 8:
    /// der Sollwert des Sequenzerziels).
    #[cfg(test)]
    ueberspringen_ohne: u8,
    /// Nur Tests: der Blockweg ganz aus. Der Bezug der Bitgleichheitstests des Blockwegs.
    #[cfg(test)]
    pub(crate) kanalblock_aus: bool,
    /// Nur Tests: wie viele Kanal-Teilblöcke der Blockweg gerechnet hat — der Beleg, dass er greift.
    #[cfg(test)]
    pub(crate) kanalbloecke_gerechnet: u64,
    #[cfg(test)]
    pub(crate) kanalblock_mutant: u8,
}

/// Die Plätze der Griffe im Mixer, wie [`super::dsp::GriffOrt::index`].
const GRIFF_STUDIO: usize = super::dsp::GriffOrt::Studio as usize;
const GRIFF_PULT: usize = super::dsp::GriffOrt::Pult as usize;

impl Mixer {
    /// Baut den Mixer. Passiert im Steuer-Thread, nicht im Callback —
    /// hier darf noch gerechnet und allokiert werden.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            ear_sources: super::ohr::quellen::SourceMeters::new(abtastrate as u32),
            live_abgriff: None,
            zeitlinien_clips: super::zeitlinienclips::ZeitlinienClips::neu(abtastrate),
            deck_clips: (0..MAX_KANAELE)
                .map(|_| super::zeitlinienclips::ZeitlinienClips::neu(abtastrate))
                .collect(),
            dateivorschau: None,
            vorschau_anteil: Glaetter::neu(abtastrate, TAU_XFADE_MS, 0.0),
            vorschau_letzter: (0.0, 0.0),
            vorschau_wechsel: Glaetter::neu(abtastrate, TAU_XFADE_MS, 1.0),
            vorschau_wechsel_start: (0.0, 0.0),
            #[cfg(test)]
            vorschau_wechsel_aus: false,
            aufnahme_herkunft: None,
            dateivorschau_rate: abtastrate as u32,
            // `from_fn` und nicht zwei hingeschriebene Aufrufe.
            decks: std::array::from_fn(|_| Deck::neu(abtastrate)),
            // Sechzehnmal `None` - 128 Byte, und kein Sequenzer, den niemand bestellt hat.
            // `[None; MAX_KANAELE]` ginge nicht: `Option<Box<_>>` ist nicht `Copy`.
            sequenzer_deck: std::array::from_fn(|_| None),
            seq_deck_anteil: std::array::from_fn(|_| Glaetter::neu(abtastrate, 2.0, 0.0)),
            seq_deck_letzter: [[0.0; 2]; MAX_KANAELE],
            seq_deck_wechsel: std::array::from_fn(|_| Glaetter::neu(abtastrate, 2.0, 1.0)),
            seq_deck_wechsel_start: [[0.0; 2]; MAX_KANAELE],
            // Startstellung: Crossfader in der Mitte, additive Kurve — beide voll.
            xfade: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_XFADE_MS, 1.0)),
            aktive_kanaele: VORGABE_KANAELE,
            // Kanal 0 auf A, Kanal 1 auf B, alles Weitere durch.
            xfade_seite: std::array::from_fn(|i| match i {
                0 => XfadeSeite::A,
                1 => XfadeSeite::B,
                _ => XfadeSeite::Durch,
            }),
            // Startstellung: Crossfader in der Mitte, additive Kurve.
            letzter_xfade: (1.0, 1.0),
            // Trim auf 0 dB, also Faktor 1,0. `from_fn` aus demselben Grund
            // wie beim EQ: `Glaetter` ist absichtlich nicht `Copy`.
            trim: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_GAIN_MS, 1.0)),
            fader: std::array::from_fn(|_| {
                Glaetter::neu(abtastrate, TAU_FADER_MS, db_zu_linear(FADER_START_DB))
            }),
            // `from_fn` statt eines Array-Literals: Der Isolator führt einen `Glaetter` für
            // seine Blende, und der ist absichtlich nicht `Copy` — aus demselben Grund wie
            // eine Zeile weiter unten bei `eq_gain`.
            eq: std::array::from_fn(|_| std::array::from_fn(|_| Isolator::neu(abtastrate))),
            // Startstellung: alle Bänder neutral. `from_fn`, weil `Glaetter`
            // absichtlich nicht `Copy` ist — ein versehentlich kopierter
            // Glätter würde seinen Rampenzustand mitschleppen.
            eq_gain: std::array::from_fn(|_| {
                std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_EQ_MS, 1.0))
            }),
            // Startstellung der Blende: 0, der Eingang geht bitgleich vorbei. Alle Bänder
            // stehen neutral, also ist die Vorgabe der Bypass — und kein Bit Unterschied zum
            // Eingang.
            eq_blende: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_EQ_BLENDE_MS, 0.0)),
            filter: std::array::from_fn(|_| Sweep::neu(abtastrate)),
            master: Glaetter::neu(abtastrate, TAU_MASTER_MS, 1.0),
            testton: Testton::neu(abtastrate),
            sequenzer: Sequenzer::neu(abtastrate),
            ereignis_frame: 0,
            live_budget: false,
            live_klau: 0,
            live_grenze: LIVE_VOICE_LIMIT,
            live_pruefen: false,
            live_luft: false,
            live_halt: false,
            live_last: 0.0,
            live_zugabe: 0,
            seq_gain: Glaetter::neu(abtastrate, TAU_GAIN_MS, db_zu_linear(SEQ_START_GAIN_DB)),
            satt: super::dsp::Satt::neu(abtastrate),
            satt_vorschau: super::dsp::Satt::neu(abtastrate),
            studio_spitze: None,
            echo: Echo::neu(abtastrate),
            hall: Hall::neu(abtastrate),
            fx_typ: Effekttyp::default(),
            fx_send: Glaetter::neu(abtastrate, TAU_GAIN_MS, 0.0),
            // Alle Kanal-Sends auf 1,0. `from_fn` aus demselben Grund wie beim Trim —
            // `Glaetter` ist absichtlich nicht `Copy`.
            deck_send: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_GAIN_MS, 1.0)),
            deck_pegel: std::array::from_fn(|_| Pegelmesser::neu(abtastrate)),
            deck_pegel_vor: std::array::from_fn(|_| Pegelmesser::neu(abtastrate)),
            master_pegel: Pegelmesser::neu(abtastrate),
            master_kette: Masterkette::neu(abtastrate),
            master_messung: Mastermessung::default(),
            stereo_messung: super::dsp::StereoMessung::default(),
            cue_ausgang: Masterausgang::neu(abtastrate),
            cue_messung: Mastermessung::default(),
            booth_ausgang: Masterausgang::neu(abtastrate),
            booth_messung: Mastermessung::default(),
            pfl: [false; MAX_KANAELE],
            cue_mix: Glaetter::neu(abtastrate, TAU_CUE_MS, CUE_MIX_START),
            cue_pegel: Glaetter::neu(abtastrate, TAU_CUE_MS, db_zu_linear(CUE_PEGEL_START_DB)),
            cue_pegelmesser: Pegelmesser::neu(abtastrate),
            cue_aktiv: false,
            // Dieselbe Zeitkonstante wie beim Kopfhörerpegel: Beides sind
            // Fader an einem Ausgang, und ein Sprung knackt an beiden gleich.
            booth_gain: Glaetter::neu(abtastrate, TAU_CUE_MS, db_zu_linear(BOOTH_PEGEL_START_DB)),
            booth_aktiv: false,
            schnitt: Schnittspieler::stumm(abtastrate),
            kanalfx: std::array::from_fn(|_| KanalFx::neu(abtastrate)),
            effektfolgen: std::array::from_fn(|_| super::effektfolge::KanalFolge::default()),
            effektfolgen_offen: false,
            #[cfg(test)]
            effektfolgen_suchen: 0,
            mithoerer: Mithoerer::stumm(abtastrate),
            // Kein Kanal.
            seq_ziel: None,
            transfer_taps: super::transfer::TransferTaps::new(abtastrate),
            transfer_stamp: [0; MAX_KANAELE],
            seq_ziel_kanal: None,
            // Bei null: Der Beat geht auf die Summe. Dieselbe Zeitkonstante
            // wie der Crossfader — die Begründung steht am Feld.
            seq_anteil: Glaetter::neu(abtastrate, TAU_XFADE_MS, 0.0),
            kanalblock: kanalblock::Kanalblock::neu(),
            griffe: std::array::from_fn(|_| super::dsp::Griffe::neu(abtastrate)),
            // Nur Tests: ohne Rekorder.
            #[cfg(test)]
            abgriff: None,
            #[cfg(test)]
            uebersprungen: 0,
            #[cfg(test)]
            ueberspringen_aus: false,
            #[cfg(test)]
            ueberspringen_ohne: 0,
            #[cfg(test)]
            kanalblock_aus: false,
            #[cfg(test)]
            kanalbloecke_gerechnet: 0,
            #[cfg(test)]
            kanalblock_mutant: 0,
        }
    }

    /// Hängt die Ringe des Schnitt-Spielers ein - einmal, beim Aufbau des
    /// Streams. Ohne Ringe ruht der Spieler und gibt Stille.
    pub(super) fn verbinde_schnitt(&mut self, seite: SpielerSeite) {
        self.schnitt.verbinde(seite);
    }

    /// Haengt den Monitor-Ring des Mikrofons ein und gibt den vorigen zurueck.
    ///
    /// Anders als beim Schnitt-Spieler geschieht das zur Laufzeit und nicht beim
    /// Aufbau.
    ///
    /// Der Rueckgabewert muss den Callback verlassen - der Aufrufer schiebt ihn auf
    /// den Muellring, wie einen verdraengten Track.
    pub(super) fn verbinde_mithoerer(&mut self, neu: Option<Mithoerring>) -> Option<Mithoerring> {
        self.mithoerer.verbinde(neu)
    }

    /// Ob das Mikrofon gerade zu hören ist.
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    pub(super) fn mithoert(&self) -> bool {
        self.mithoerer.haengt()
    }

    /// Schaltet den Cue-Weg ein — einmal, beim Aufbau des Streams.
    ///
    /// Ein Schalter beim Bauen und kein Befehl zur Laufzeit: Ob es einen
    /// zweiten Ausgang gibt, entscheidet sich beim Aufbau des Streams. Ein
    /// Gerätewechsel baut den Callback neu und ruft dies wieder — oder eben
    /// nicht.
    pub(crate) fn cue_einschalten(&mut self) {
        self.cue_aktiv = true;
    }

    /// Schaltet den Booth-Weg ein — einmal, beim Aufbau.
    ///
    /// Wort für Wort dieselbe Begründung wie eine Funktion darüber: Ob es
    /// einen dritten Ausgang gibt, entscheidet sich beim Aufbau des Streams,
    /// nicht zur Laufzeit.
    pub(crate) fn booth_einschalten(&mut self) {
        self.booth_aktiv = true;
    }

    /// Ob der Wechsel von einer hörbaren Vorschau zur nächsten überblendet wird. Im Betrieb immer; nur ein Test
    /// schaltet ihn ab, um zu zeigen, dass ohne ihn der Ausgang beim Ersetzen springt.
    #[inline]
    fn vorschau_wechsel_an(&self) -> bool {
        #[cfg(test)]
        {
            !self.vorschau_wechsel_aus
        }
        #[cfg(not(test))]
        {
            true
        }
    }

    /// Verteilt die zwei Crossfader-Gains auf die Kanäle.
    ///
    /// Ein Kanal auf `Durch` bekommt 1,0 — er ist vom Fader unberührt. Das
    /// ist keine dritte Kurve, sondern die Abwesenheit einer.
    fn xfade_anwenden(&mut self) {
        let (a, b) = self.letzter_xfade;
        for i in 0..MAX_KANAELE {
            let ziel = match self.xfade_seite[i] {
                XfadeSeite::A => a,
                XfadeSeite::B => b,
                XfadeSeite::Durch => 1.0,
            };
            self.xfade[i].setze_ziel(ziel);
        }
    }

    /// Ein Sequenzer-Befehl an den globalen Sequenzer — nur fuer Tests.
    ///
    /// Im Produktionsweg gibt es sie nicht — dort steht die Adresse ausgeschrieben.
    #[cfg(test)]
    #[must_use = "ein verdraengter Track darf im Callback nicht fallen gelassen werden"]
    pub fn seq_global(&mut self, befehl: SeqBefehl) -> Option<Abfall> {
        self.befehl(befehl.an(Seqadresse::Global))
    }

    #[cfg(test)]
    pub(crate) fn owned_instanzprobe_fuer_test(&self) -> super::sequenzer::OwnedInstanzprobe {
        self.sequenzer.owned_instanzprobe_fuer_test()
    }

    /// Nimmt einen Befehl entgegen.
    ///
    /// Gibt einen verdrängten Track zurück. Der Aufrufer muss ihn entsorgen — hier fallen
    /// lassen hiesse `dealloc` im Callback.
    #[must_use = "ein verdraengter Track darf im Callback nicht fallen gelassen werden"]
    pub fn befehl(&mut self, befehl: impl Into<AudioBefehl>) -> Option<Abfall> {
        let befehl = befehl.into();
        match befehl {
            AudioBefehl::EffektfolgeSetzen(ziel, neu) => {
                // Ab hier kann eine Folge einen Kasten tragen, der als Abfall herauskommt.
                self.effektfolgen_offen = true;
                let alt = match ziel {
                    super::EffektZiel::Deck { deck } => self.effektfolgen[deck.index()].setze(neu),
                    super::EffektZiel::Stimme { seq_deck, stimme } => {
                        let seq = match seq_deck {
                            None => Some(&mut self.sequenzer),
                            Some(deck) => self.sequenzer_deck[deck.index()].as_deref_mut(),
                        };
                        match seq {
                            Some(seq) => seq.setze_effektfolge(usize::from(stimme), neu),
                            None => Some(neu),
                        }
                    }
                };
                return alt.map(Abfall::Effektfolge);
            }
            AudioBefehl::EffektfolgeTempo(deck, bpm) => {
                if bpm.is_finite() {
                    self.effektfolgen[deck.index()].tempo(bpm.clamp(20.0, 300.0));
                }
            }
            // Ein Live-Wert in die gebaute Folge.
            AudioBefehl::EffektParam {
                ziel,
                revision,
                index,
                kennung,
                wert,
                gleiten,
            } => match ziel {
                super::EffektZiel::Deck { deck } => {
                    self.effektfolgen[deck.index()]
                        .live_wert(revision, index, kennung, wert, gleiten);
                }
                super::EffektZiel::Stimme { seq_deck, stimme } => {
                    let seq = match seq_deck {
                        None => Some(&mut self.sequenzer),
                        Some(deck) => self.sequenzer_deck[deck.index()].as_deref_mut(),
                    };
                    if let Some(seq) = seq {
                        seq.effektfolge_wert(
                            usize::from(stimme),
                            revision,
                            index,
                            kennung,
                            wert,
                            gleiten,
                        );
                    }
                }
            },
            // Die verdrängte Bank (aus der keine Stimme mehr liest) geht hinaus; die eben abgelöste wartet in
            // `vorige`, bis ihre Stimmen ausgeblendet sind (`zeitlinien_clips_abfall`).
            AudioBefehl::ZeitlinienClips(adresse, neu) => {
                if neu.as_deref().is_some_and(|b| b.adresse() != adresse) {
                    return neu.map(Abfall::ZeitlinienClips);
                }
                // Ohne Spieler an der Adresse (16 bis 254) geht die Bank ebenfalls hinaus — nie hier fallen lassen.
                return match (self.clips_an(adresse), neu) {
                    (Some(spieler), Some(bank)) if bank.ist_nahtlos() => spieler
                        .setze_bank_nahtlos(bank)
                        .map(Abfall::ZeitlinienClips),
                    (Some(spieler), neu) => spieler.setze_bank(neu).map(Abfall::ZeitlinienClips),
                    (None, neu) => neu.map(Abfall::ZeitlinienClips),
                };
            }
            AudioBefehl::DateivorschauSetzen(mut neu) => {
                if neu
                    .as_ref()
                    .is_some_and(|p| p.abtastrate() != self.dateivorschau_rate)
                {
                    return neu.map(Abfall::Dateivorschau);
                }
                if let Some(p) = &mut neu {
                    if self.alles_ruht() {
                        // Ruht der Mixer, gibt es kein Live-Programm, das man überblenden müsste: Die Vorschau steht
                        // sofort voll — ein Dateianfang auf einem Transienten wird in der Stille nicht verwischt.
                        // Gefragt wird vor dem Ersetzen: Ein noch aktiver alter Spieler ist keine Ruhe.
                        self.vorschau_anteil.setze_sofort(1.0);
                        self.vorschau_letzter = (0.0, 0.0);
                        self.vorschau_wechsel.setze_sofort(1.0);
                    } else if (self.dateivorschau.as_ref()).is_some_and(|alt| p.uebernimm(alt)) {
                        // Dieselbe Stelle in neuer Fassung: Der Spieler geht dort weiter, wo der alte steht, und
                        // blendet selbst. Anteil und Wechsel laufen, wie sie stehen.
                    } else if self.vorschau_anteil.wert() > 0.0 && self.vorschau_wechsel_an() {
                        // Eine hörbare Vorschau wird durch eine andere ersetzt — der Normalfluss: Die Oberfläche
                        // startet die neue, ohne die alte anzuhalten. Der Anteil steht auf 1 oder blendet gerade; was
                        // wechselt, ist die Quelle dahinter, vom gehaltenen alten Frame zum neuen Spieler.
                        self.vorschau_wechsel_start = self.vorschau_letzter;
                        self.vorschau_wechsel.setze_sofort(0.0);
                    } else {
                        self.vorschau_wechsel.setze_sofort(1.0);
                    }
                }
                return std::mem::replace(&mut self.dateivorschau, neu).map(|mut alt| {
                    // Der verdrängte Spieler meldet sich ein letztes Mal als frei, bevor er in den Abfall geht: Halt und
                    // Entfernen treffen im selben Block ein, danach schreibt niemand mehr in seinen Bericht, und der
                    // stünde sonst bei „aktiv“ still. Die Blende läuft auf dem gehaltenen Wert weiter.
                    alt.stop();
                    alt.melde();
                    Abfall::Dateivorschau(alt)
                });
            }
            AudioBefehl::DateivorschauStop => {
                if let Some(p) = &mut self.dateivorschau {
                    // Nicht `stop()`: Der Ausgang bleibt belegt, bis der Anteil auf 0 eingerastet ist. Erst dann ruft
                    // die Mischschleife `stop()`, und der Bericht sagt „frei“, wenn es wahr ist.
                    p.ausblenden();
                    p.melde();
                }
            }
            // ── Das Mithoeren
            //
            // Der Ring kommt nicht hier durch: Er wandert durch einen
            // eigenen Kanal (`Mixer::verbinde_mithoerer`), weil
            // `AudioBefehl` `Clone + Debug` ist und ein Ringgriff keines
            // von beidem sein kann. Die zwei Schalter darunter sind
            // dagegen blosse Zahlen und gehen den gewoehnlichen Weg.
            AudioBefehl::MikroWege { anlage, kopfhoerer } => {
                self.mithoerer.wege(anlage, kopfhoerer)
            }
            // `is_finite` wie bei jedem anderen Pegel. Ein NaN kippt den Glaetter
            // unwiderruflich, und weil dieser Summand in `summe_l/r` und `cue_l/r` geht,
            // vergiftete er von da an das ganze Programm — nicht nur den Mikrofonweg.
            AudioBefehl::MikroGain(faktor) => {
                if faktor.is_finite() {
                    self.mithoerer.setze_gain(faktor);
                }
            }
            AudioBefehl::TestTon(an) => self.testton.schalte(an),
            // `is_finite` wie bei `MikroGain` und `SchnittMasterDb`. Der Handler in
            // `server/ws.rs` prüft den Bereich, aber der Callback verlässt sich nicht auf seinen
            // Absender: Ein `NaN` oder `∞` kippt den Glätter unwiderruflich, und der Testton steht
            // in der Summe.
            AudioBefehl::TestFrequenz(hz) => {
                if hz.is_finite() {
                    self.testton
                        .setze_frequenz(hz.clamp(0.0, TEST_FREQUENZ_HZ_MAX));
                }
            }
            AudioBefehl::TestGainDb(db) => {
                if db.is_finite() {
                    self.testton
                        .setze_gain(db_zu_linear(db.min(TEST_GAIN_DB_MAX)));
                }
            }

            AudioBefehl::SchnittPlay(an) => self.schnitt.play(an),
            // `is_finite` und eine obere Klemme. Der Handler in `server/ws.rs` reicht den
            // Wert unverändert durch („nicht geprüft“), und `db_zu_linear(NaN)` ist NaN.
            AudioBefehl::SchnittMasterDb(db) => {
                if db.is_finite() {
                    self.schnitt
                        .setze_master_db(db.min(super::schnitt::DB_HOCH));
                }
            }
            AudioBefehl::SchnittFrames(n) => self.schnitt.setze_frames(n),
            AudioBefehl::SchnittSpringen(ziel, epoche) => self.schnitt.springe(ziel, epoche),
            AudioBefehl::SchnittEpoche(epoche, ab) => self.schnitt.epoche(epoche, ab),
            AudioBefehl::SchnittLoop(von, bis) => self.schnitt.setze_schleife(von, bis),
            AudioBefehl::SchnittLoopAus => self.schnitt.schleife_aus(),
            AudioBefehl::DeckLade(d, track) => {
                self.transfer_stamp[d.index()] = 0;
                self.transfer_taps.clear(d);
                return self.decks[d.index()].lade(track).map(Abfall::from);
            }
            AudioBefehl::DeckStreamLade(d, stream) => {
                self.transfer_stamp[d.index()] = 0;
                self.transfer_taps.clear(d);
                return self.decks[d.index()].lade_stream(stream).map(Abfall::from);
            }
            AudioBefehl::DeckStreamFenster(d, stream) => {
                return Some(self.decks[d.index()].aktualisiere_stream(stream).into());
            }
            AudioBefehl::DeckEntlade(d) => {
                self.transfer_stamp[d.index()] = 0;
                self.transfer_taps.clear(d);
                return self.decks[d.index()].entlade().map(Abfall::from);
            }
            AudioBefehl::DeckPlay(d) => self.decks[d.index()].play(),
            AudioBefehl::DeckQuellMarke(d, stamp) => self.transfer_stamp[d.index()] = stamp,
            // Angehalten: Kein Akkord bleibt in der Kette dieses Kanals stehen.
            AudioBefehl::DeckPause(d) => {
                self.decks[d.index()].pause();
                self.effektfolgen[d.index()].lauf_endet();
            }
            AudioBefehl::DeckStop(d) => {
                self.decks[d.index()].stop();
                self.effektfolgen[d.index()].lauf_endet();
            }
            // Der Rücksprung des Cue-Knopfs: Felder setzen wie bei Stop, kein Heap, kein Schloss.
            AudioBefehl::DeckStopBei(d, frame) => {
                self.decks[d.index()].stop_bei(frame);
                self.effektfolgen[d.index()].lauf_endet();
            }
            AudioBefehl::DeckSuche(d, frame) => self.decks[d.index()].suche(frame),
            AudioBefehl::DeckSpringeRelativ(d, frames) => {
                self.decks[d.index()].springe_relativ(frames);
            }
            // Ein `powf` je Reglerbewegung, wie beim Trim darunter und beim Summenregler:
            // Verboten wäre eines je Sample.
            //
            // `is_finite` vor `db_zu_linear`: Der Vergleich `db <= STILLE_DB` ist bei NaN
            // nie wahr, also liefert `powf` NaN zurück; bei +unendlich liefert `powf`
            // ebenfalls unendlich.
            AudioBefehl::DeckGainDb(d, db) => {
                if db.is_finite() {
                    // Und der Handgriff gewinnt: Eine Automationsspur stellt denselben Glätter,
                    // also gilt hier wie dort der letzte Schreiber. Vorrang bekommt keiner von beiden
                    // — das wäre ein zweiter Zustand.
                    self.fader[d.index()].setze_ziel(db_zu_linear(db));
                }
            }
            // Ein `powf` je Reglerbewegung. Was verboten wäre, ist ein `powf` je Sample;
            // deshalb steht es hier und nicht in `rendere`.
            AudioBefehl::DeckTrimDb(d, db) => {
                if db.is_finite() {
                    self.trim[d.index()].setze_ziel(db_zu_linear(db));
                }
            }

            // Der Effekt-Send dieses Kanals. Kein `powf`: Der Wert ist schon der Faktor — 0
            // bis 1, wie `CueMix`.
            AudioBefehl::DeckSendGain(d, wert) => {
                if wert.is_finite() {
                    self.deck_send[d.index()].setze_ziel(wert.clamp(0.0, 1.0));
                }
            }

            // `clamp` lässt NaN unverändert durch (weder `<` noch `>` ist
            // für NaN wahr) — derselbe Durchschlag wie bei `CueMix` oben,
            // hier verworfen statt ersetzt.
            AudioBefehl::DeckEqGain(deck, band, gain) => {
                if gain.is_finite() {
                    self.eq_gain[deck.index()][band.index()].setze_ziel(gain.clamp(0.0, 4.0));
                }
            }
            // Beide Seiten desselben Decks, denn beide tragen dieselbe Weiche. Gerechnet
            // werden zehn `tan()` — fünf je Kanal, einmal je Befehl.
            AudioBefehl::DeckEqTrennung(deck, tief_hz, hoch_hz) => {
                for kanal in self.eq[deck.index()].iter_mut() {
                    kanal.setze_trennung(tief_hz, hoch_hz);
                }
            }
            AudioBefehl::DeckLoop(deck, von, bis) => {
                self.decks[deck.index()].setze_loop(von, bis);
            }
            AudioBefehl::DeckBeatloop(deck, von, bis) => {
                self.decks[deck.index()].setze_beatloop(von, bis);
            }
            AudioBefehl::DeckLoopAus(deck) => self.decks[deck.index()].loop_aus(),
            AudioBefehl::DeckLoopNaht(deck, sanft) => {
                self.decks[deck.index()].setze_loop_naht(sanft);
            }
            AudioBefehl::DeckSlip(deck, an) => self.decks[deck.index()].setze_slip(an),
            AudioBefehl::DeckSlipPosition(deck, frame) => {
                self.decks[deck.index()].stelle_slip_position_wieder_her(frame)
            }
            AudioBefehl::DeckPitch(deck, faktor) => {
                self.decks[deck.index()].setze_pitch(faktor);
            }
            AudioBefehl::DeckKeylock(deck, an) => {
                self.decks[deck.index()].setze_keylock(an);
            }
            AudioBefehl::DeckFilter(deck, stellung, guete) => {
                self.filter[deck.index()].stelle(stellung, guete);
            }
            // Nur ein Feld setzen und eine Kennlinie rechnen — dieselbe Sorte Arbeit wie eine
            // Zeile darüber.
            AudioBefehl::DeckFilterTyp(deck, art) => {
                self.filter[deck.index()].setze_art(art);
            }
            AudioBefehl::Crossfader { a, b } => {
                // Die Kurve rechnet weiter der Steuerpfad und schickt zwei Zahlen. Welcher Kanal
                // welche bekommt, entscheidet seine Zuweisung — deshalb bleibt der Befehl klein
                // genug fuer den 24-Byte-Ring, auch bei sechzehn Kanaelen.
                self.letzter_xfade = (a.clamp(0.0, 1.0), b.clamp(0.0, 1.0));
                self.xfade_anwenden();
            }
            AudioBefehl::XfadeSeite(deck, seite) => {
                self.xfade_seite[deck.index()] = seite;
                // Sofort neu rampen: Sonst haengt der Kanal bis zur
                // naechsten Faderbewegung auf seinem alten Gain - und wer
                // gerade umgelegt hat, hoert nichts passieren.
                self.xfade_anwenden();
            }
            AudioBefehl::Satt(an) => {
                self.satt.setze(an);
                self.satt_vorschau.setze(an);
            }
            // Derselbe Durchschlag wie bei `DeckGainDb`: verworfen statt
            // ersetzt, der Zustand bleibt stehen.
            AudioBefehl::MasterGainDb(db) => {
                if db.is_finite() {
                    self.master.setze_ziel(db_zu_linear(db));
                }
            }
            // Ein Band des Master-Isolators. Der Faktor kommt fertig aus dem Steuer-Pfad,
            // genau wie beim Deck-EQ zwei Dutzend Zeilen weiter oben.
            AudioBefehl::MasterEqGain(band, gain) => self.master_kette.setze_eq(band, gain),
            // Der Master-Filter. Erst die Art, dann die Stellung
            AudioBefehl::MasterFilter(art, stellung, guete) => {
                self.master_kette.setze_filter(art, stellung, guete);
            }
            // Der Limiter. Ein Byte und ein `powf` je Umschaltung
            AudioBefehl::LimiterSetzen(stufe) => self.master_kette.setze_limiter(stufe),
            AudioBefehl::MasterAusgang(modus, drive, qualitaet) => {
                self.master_kette
                    .setze_ausgang_mit_qualitaet(modus, drive, qualitaet);
                if self.cue_aktiv {
                    self.cue_ausgang
                        .setze_mit_qualitaet(modus, drive, qualitaet);
                } else {
                    self.cue_ausgang
                        .setze_mit_qualitaet_sofort(modus, drive, qualitaet);
                }
                if self.booth_aktiv {
                    self.booth_ausgang
                        .setze_mit_qualitaet(modus, drive, qualitaet);
                } else {
                    self.booth_ausgang
                        .setze_mit_qualitaet_sofort(modus, drive, qualitaet);
                }
            }
            AudioBefehl::KanaeleSetzen(n) => {
                // Klemmen, obwohl der Steuerpfad das schon tut: Ein Feldzugriff daneben waere ein
                // Panic im Callback.
                self.aktive_kanaele = usize::from(n).clamp(1, MAX_KANAELE);
                for i in self.aktive_kanaele..MAX_KANAELE {
                    if let Some(deck) = DeckId::neu(i as u8) {
                        self.transfer_taps.forget(deck);
                    }
                    self.transfer_taps.quelle_weg(i as u8);
                }

                // Kein Entladen: Das gäbe einen verdrängten Track zurück, den der Callback nicht
                // entsorgen darf. Das Entladen macht der Steuerpfad, bevor er diesen Befehl
                // schickt.
                for i in self.aktive_kanaele..MAX_KANAELE {
                    self.decks[i].pause();
                    // Ein Kanal jenseits der Kanalzahl wird weder gerechnet noch gefragt
                    // (`alles_ruht`), sein Ring steht still — und spielte beim Wiedereinschalten die
                    // Fahne von vor der Pause als Geisterecho weiter, auf einem Kanal, auf dem nichts
                    // mehr läuft. Gelöscht wird nur die Fahne, nicht die Einstellung des Slots, und
                    // nur, wo etwas steht (`KanalFx::leeren` fragt `ruht()`): Ein ruhender Slot kostet
                    // hier zwei Vergleiche.
                    self.kanalfx[i].leeren();
                }

                // Und die Zuweisung des Sequenzers geht mit.
                if self
                    .seq_ziel
                    .is_some_and(|z| usize::from(z) >= self.aktive_kanaele)
                {
                    self.seq_ziel = None;
                    self.seq_anteil.setze_ziel(0.0);
                }
            }
            // Ein Sequenzer-Befehl, an seine Adresse zugestellt.
            AudioBefehl::Seq(adresse, seqbefehl) => {
                return self.seq_befehl(adresse, seqbefehl);
            }
            // Der Sequenzer eines Decks kommt oder geht.
            //
            // `replace` und `take` geben den alten Kasten heraus, und er faehrt ueber den
            // Muellring zurueck.
            AudioBefehl::SeqDeckSetzen(deck, kasten) => {
                // Ein neuer Kasten bringt seine eigenen Folgen mit; ob eine davon etwas abzugeben hat, sagt erst die
                // nächste vollständige Suche.
                self.effektfolgen_offen = true;
                self.transfer_stamp[deck.index()] = 0;
                self.transfer_taps.clear(deck);
                // Und als Quelle ist der alte Kasten ab hier weg — auch bei einem Ersatz, der still beginnt. `clear`
                // darüber trifft nur Routen mit diesem Deck als Ziel.
                self.transfer_taps.quelle_weg(deck.index() as u8);
                if kasten.is_some() {
                    // Auch ein Ersatzkasten beginnt am letzten Quellenwert.
                    // Der alte Kasten darf sofort ueber den Muellkanal gehen.
                    self.seq_deck_wechsel_start[deck.index()] = self.seq_deck_letzter[deck.index()];
                    self.seq_deck_wechsel[deck.index()].setze_sofort(0.0);
                    self.seq_deck_wechsel[deck.index()].setze_ziel(1.0);
                }
                self.seq_deck_anteil[deck.index()].setze_ziel(if kasten.is_some() {
                    1.0
                } else {
                    0.0
                });
                let live = self.live_budget;
                let platz = &mut self.sequenzer_deck[deck.index()];
                let alt = match kasten {
                    Some(mut neuer) => {
                        // Der neue zählt mit; geteilt wird nichts: Der Einbau nimmt keinem anderen Sequenzer eine
                        // klingende Stimme.
                        if live {
                            neuer.live_ein();
                        }
                        platz.replace(neuer)
                    }
                    None => platz.take(),
                };
                return alt.map(Abfall::Sequenzer);
            }
            // Der Insert-Slot eines Kanals. Ein Befehl fuer den ganzen Slot; das Klemmen
            // und Pruefen steht in `KanalFx::setze`, damit es nicht an zwei Stellen lebt.
            AudioBefehl::KanalEffektSetzen {
                deck,
                typ,
                anteil,
                zeit_s,
                laenge,
                daempfung,
                umgangen,
            } => self.kanalfx[deck.index()].setze(typ, anteil, zeit_s, laenge, daempfung, umgangen),
            AudioBefehl::EffektSetzen {
                typ,
                send,
                zeit_s,
                laenge,
                daempfung,
            } => {
                self.fx_typ = typ;
                // Die Werte für Zeit, Rückkopplung und Dämpfung prüfen die Setter der Bausteine
                // selbst (`Echo`, `Hall`): Ein nicht endlicher Wert lässt dort die Einstellung
                // stehen.
                if send.is_finite() {
                    self.fx_send.setze_ziel(send.clamp(0.0, 1.0));
                }
                match typ {
                    Effekttyp::Echo => {
                        self.echo.setze_zeit(f64::from(zeit_s));
                        self.echo.setze_rueckkopplung(laenge);
                        self.echo.setze_daempfung(daempfung);
                    }
                    Effekttyp::Hall => {
                        self.hall.setze_groesse(laenge);
                        self.hall.setze_daempfung(daempfung);
                    }
                }
            }
            // Der PFL-Schalter eines Kanals. Ein Feld setzen, sonst nichts: Der Abgriff ist
            // parallel, er ändert am Klang der Anlage keine Zeile.
            AudioBefehl::Pfl(deck, an) => self.pfl[deck.index()] = an,
            // Cue/Master und Kopfhörerpegel. Beide kommen als fertige Faktoren aus dem
            // Steuerpfad — dieselbe Aufteilung wie bei den EQ-Bändern: Ein `powf` je
            // Reglerbewegung ist billig, eines je Sample wäre verboten.
            AudioBefehl::CueMix(wert) => {
                // `is_finite` vor dem Klemmen: `f32::clamp` und `f32::max` lassen NaN
                // unverändert durch. Ein NaN als Rampenziel bliebe für immer stehen —
                // `nah_genug(NaN, _)` ist nie wahr —, verdürbe die Quadratsumme der Cue-Anzeige
                // dauerhaft und hielte `alles_ruht` auf ewig `false`.
                let w = if wert.is_finite() {
                    wert
                } else {
                    CUE_MIX_START
                };
                let w = w.clamp(0.0, 1.0);
                if self.cue_aktiv {
                    self.cue_mix.setze_ziel(w);
                } else {
                    self.cue_mix.setze_sofort(w);
                }
            }
            AudioBefehl::CuePegel(faktor) => {
                // Wie eine Handvoll Zeilen darüber: NaN und Unendlich
                // kommen durch `max` hindurch.
                let f = if faktor.is_finite() { faktor } else { 0.0 };
                let f = f.max(0.0);
                if self.cue_aktiv {
                    self.cue_pegel.setze_ziel(f);
                } else {
                    self.cue_pegel.setze_sofort(f);
                }
            }
            // Der Booth-Pegel. Wort für Wort dieselbe Form wie `CuePegel` darüber, mit
            // demselben NaN-Schutz und derselben Fallunterscheidung: Ohne Weg wird gesetzt
            // statt gerampt.
            AudioBefehl::BoothPegel(faktor) => {
                let f = if faktor.is_finite() { faktor } else { 0.0 };
                let f = f.max(0.0);
                if self.booth_aktiv {
                    self.booth_gain.setze_ziel(f);
                } else {
                    self.booth_gain.setze_sofort(f);
                }
            }
            AudioBefehl::PegelZuruecksetzen => {
                // Beide Abgriffe je Kanal. Nur den einen zu quittieren hiesse,
                // dass die Clip-Lampe des anderen für immer leuchtet.
                for p in self.deck_pegel.iter_mut().chain(&mut self.deck_pegel_vor) {
                    p.gehalten_zuruecksetzen();
                }
                self.master_pegel.gehalten_zuruecksetzen();
                self.cue_pegelmesser.gehalten_zuruecksetzen();
                self.master_kette.ausgang_quittiere();
                self.cue_ausgang.quittiere();
                self.booth_ausgang.quittiere();
            }

            AudioBefehl::GriffDruecken(ort, druck) => self.griffe[ort.index()].druecke(druck),
            AudioBefehl::GriffLoesen(ort, griff) => {
                for o in super::dsp::GriffOrt::ALLE {
                    if ort.is_none_or(|gemeint| gemeint == o) {
                        match griff {
                            Some(g) => self.griffe[o.index()].loese(g),
                            None => self.griffe[o.index()].loese_alle(),
                        }
                    }
                }
            }
            AudioBefehl::GriffTaktFrame {
                ort,
                frame,
                lage,
                schlag_frames,
            } => self.griffe[ort.index()].setze_takt_bei(
                frame,
                f64::from(lage),
                f64::from(schlag_frames),
            ),
            // Wie beim Angleichen: Der Callback kennt die Deckposition in genau diesem Frame, der Steuerpfad nicht.
            AudioBefehl::GriffTaktDeck {
                ort,
                deck,
                anker_s,
                intervall_s,
            } => {
                let d = &self.decks[deck.index()];
                let (rate, pitch) = (f64::from(d.track_rate()), d.pitch());
                let intervall = f64::from(intervall_s);
                if rate > 0.0 && pitch > 0.0 && intervall > 0.0 {
                    let lage = (d.hoerframe() as f64 / rate - f64::from(anker_s)) / intervall;
                    self.griffe[ort.index()].setze_takt_sekunden(lage, intervall / pitch);
                }
            }
            AudioBefehl::GriffTaktSequenzer(ort) => {
                if let Some((lage, schlag_frames)) = self.sequenzer.taktlage() {
                    self.griffe[ort.index()].setze_takt(lage, schlag_frames);
                }
            }
            AudioBefehl::GriffTaktFrei { ort, bpm } => {
                let griffe = &mut self.griffe[ort.index()];
                // Ein klingender Griff hat seinen Takt schon; ein zweiter Druck verschöbe ihn.
                if griffe.ruht() && bpm > 0.0 {
                    griffe.setze_takt_sekunden(0.0, 60.0 / f64::from(bpm));
                }
            }

            // Die Zeitmarke klingt nicht. Sie wird schon in `befehle_abholen` abgefangen und
            // kommt hier nie an — dieser Arm steht trotzdem da, weil der `match` erschoepfend
            // ist und ein Auffangarm (`_ =>`) jeden kuenftigen Befehl stillschweigend
            // verschlucken wuerde.
            AudioBefehl::Zeitmarke(_)
            | AudioBefehl::DeckTransportMarke(..)
            | AudioBefehl::WiederaufbauMarke(_)
            | AudioBefehl::DeckGruppenstart(..)
            | AudioBefehl::MonoVorschau(_) => {}
        }
        None
    }

    /// Ein Sequenzer-Befehl, an seine Adresse zugestellt.
    ///
    /// Drei der vierunddreissig meinen gar nicht nur den Sequenzer, sondern das
    /// Pult um ihn herum, und die bleiben deshalb hier: `Angleichen` liest die Decks,
    /// `GainDb` und `Ziel` schreiben Mixer-Felder.
    ///
    /// Genau diese drei sind die Stelle, an der die Trennung nicht von selbst gilt:
    /// [`Self::seq_an`] ist trennsicher durch Bauart — es bekommt einen `&mut
    /// Sequenzer` und kann gar nichts anderes anfassen —, diese drei nur durch
    /// Sorgfalt.
    fn seq_befehl(&mut self, adresse: Seqadresse, befehl: SeqBefehl) -> Option<Abfall> {
        match befehl {
            SeqBefehl::Angleichen {
                deck,
                anker_s,
                intervall_s,
                grundpitch,
            } => {
                // Tempo und Schlag in einem Zug — und beides hier gerechnet,
                // nicht im Steuerpfad: Der Callback kennt die Deck-Position
                // in genau diesem Frame. Der Steuerpfad kennt sie mit bis zu
                // einer Blockperiode Verzug, und 10 ms sind bei 128 bpm 2 %
                // eines Schlags — hörbar als Flam.
                let d = &self.decks[deck.index()];
                let rate = d.track_rate();
                // Mitten in einer Phasenkorrektur ist das Tempo des Decks absichtlich verstellt; der Sequenzer behielte
                // es. Dann gilt das Grundtempo, das der Steuerpfad mitschickt.
                let pitch = if grundpitch > 0.0 {
                    f64::from(grundpitch)
                } else {
                    d.pitch()
                };
                // Die gehörte Stelle: Der Lesekopf liegt unter Key-Lock rund 27 ms davor.
                let position = d.hoerframe();
                let intervall = f64::from(intervall_s);

                // Die Adresse gilt auch hier. Ohne Sequenzer an dieser Adresse wird der Befehl
                // verworfen — er traegt keinen Haufen, aber er geht durch dieselbe Tuer wie jeder
                // andere, damit es nur eine Regel gibt.
                let seq = match adresse {
                    Seqadresse::Global => &mut self.sequenzer,
                    Seqadresse::Deck(z) => match self.sequenzer_deck[z.index()].as_deref_mut() {
                        Some(eigener) => eigener,
                        None => {
                            return Self::verwirf(SeqBefehl::Angleichen {
                                deck,
                                anker_s,
                                intervall_s,
                                grundpitch,
                            });
                        }
                    },
                };

                if rate > 0 && intervall > 0.0 && intervall.is_finite() {
                    // Das Beatgrid gilt für den Track in Originaltempo.
                    // Läuft das Deck schneller, rücken die Beats zusammen —
                    // dieselbe Umrechnung wie in der Wellenform-Nahansicht.
                    let intervall_effektiv = intervall / pitch;
                    if intervall_effektiv > 0.0 {
                        seq.setze_bpm(60.0 / intervall_effektiv);

                        let pos_s = position as f64 / f64::from(rate);
                        let seit_anker = pos_s - f64::from(anker_s);
                        // JavaScripts `%` und Rusts `%` behalten beide das
                        // Vorzeichen des Dividenden. Vor dem Anker wäre die
                        // Phase sonst negativ.
                        let phase = ((seit_anker % intervall) + intervall) % intervall;
                        seq.phase_setzen((phase / intervall) as f32);
                    }
                }
            }
            // Der Pegel des globalen Sequenzers. Ein Deck-Sequenzer hat keinen eigenen: Er
            // geht durch den Kanalzug seines Decks, und dessen Pegel ist der Kanalfader.
            SeqBefehl::GainDb(db) => match adresse {
                Seqadresse::Global => {
                    self.seq_gain.setze_ziel(db_zu_linear(db));
                    self.satt.setze_regler(db);
                    self.satt_vorschau.setze_regler(db);
                }
                Seqadresse::Deck(_) => return Self::verwirf(SeqBefehl::GainDb(db)),
            },
            // Welcher Kanal den Sequenzer führt. Zwei Felder setzen, sonst nichts — dieselbe
            // Sorte Arbeit wie beim PFL-Schalter.
            SeqBefehl::Transfer(target, mask) => {
                let (source, da) = match adresse {
                    Seqadresse::Global => (255, true),
                    Seqadresse::Deck(d) => (
                        d.index() as u8,
                        self.sequenzer_deck[d.index()].is_some() && d.index() < self.aktive_kanaele,
                    ),
                };
                self.transfer_taps
                    .set(source, target, if da { mask } else { 0 });
            }
            SeqBefehl::Ziel(ziel) => match adresse {
                Seqadresse::Global => {
                    self.seq_ziel = ziel.map(|d| d.index() as u8);
                    let ein = self.seq_ziel.is_some() && self.seq_ziel == self.seq_ziel_kanal;
                    self.seq_anteil.setze_ziel(if ein { 1.0 } else { 0.0 });
                }
                Seqadresse::Deck(_) => return Self::verwirf(SeqBefehl::Ziel(ziel)),
            },
            sonst => {
                let seq = match adresse {
                    Seqadresse::Global => &mut self.sequenzer,
                    // Gibt es dort keinen, wird der Befehl verworfen - und nicht heimlich an den
                    // globalen umgeleitet. Der Steuer-Pfad haelt den Spiegel und adressiert nie einen,
                    // den es nicht gibt.
                    Seqadresse::Deck(d) => match self.sequenzer_deck[d.index()].as_deref_mut() {
                        Some(eigener) => eigener,
                        // Der Befehl wird verworfen - aber er faellt hier nicht: Ein `SeqBefehl::Clip`
                        // gaebe seinen `Arc` frei, ein `SeqBefehl::Spurspeicher` bis zu 256 kB Haufen,
                        // beides im Audio-Thread.
                        None => return Self::verwirf(sonst),
                    },
                };
                return Self::seq_an(seq, sonst);
            }
        }
        None
    }

    /// Gibt den Haufeninhalt eines verworfenen Sequenzer-Befehls heraus.
    ///
    /// Gerufen wird sie an genau einer Stelle: wenn ein Befehl an ein Deck adressiert
    /// ist, das keinen eigenen Sequenzer hat. Der Befehl wirkt dann nicht — aber sein
    /// Inhalt darf trotzdem nicht im Callback fallen.
    fn verwirf(befehl: SeqBefehl) -> Option<Abfall> {
        match befehl {
            SeqBefehl::Clip(_, puffer) => puffer.map(Abfall::Track),
            SeqBefehl::Spurspeicher(kasten, _) => Some(Abfall::Spuren(kasten)),
            SeqBefehl::GeraetSatz(satz) => Some(Abfall::Geraetesatz(satz)),
            SeqBefehl::KlangTafel(tafel) => tafel.map(Abfall::KlangTafel),
            SeqBefehl::Angleichen { .. }
            | SeqBefehl::Start
            | SeqBefehl::Stop
            | SeqBefehl::Bpm(_)
            | SeqBefehl::GainDb(_)
            | SeqBefehl::StimmeGain(..)
            | SeqBefehl::Schritt(..)
            | SeqBefehl::Leeren(_)
            | SeqBefehl::Note(_)
            | SeqBefehl::PlatzKopie(..)
            | SeqBefehl::Platz(_)
            | SeqBefehl::Kettenglied(..)
            | SeqBefehl::KettenLaenge(_)
            | SeqBefehl::SchrittNote(..)
            | SeqBefehl::SchrittGate(..)
            | SeqBefehl::SchrittVelocity(..)
            | SeqBefehl::AutomationSetzen(_)
            | SeqBefehl::Swing(_)
            | SeqBefehl::Humanize(..)
            | SeqBefehl::SchrittRatchet(..)
            | SeqBefehl::Choke(..)
            | SeqBefehl::StimmenZahl(_)
            | SeqBefehl::StimmeEq(..)
            | SeqBefehl::StimmeFilter(..)
            | SeqBefehl::StimmeFilterTyp(..)
            | SeqBefehl::StimmenFx { .. }
            | SeqBefehl::StimmeSend(..)
            | SeqBefehl::ClipTonhoehe(..)
            | SeqBefehl::Mix(_)
            | SeqBefehl::Ziel(_)
            | SeqBefehl::Transfer(..)
            | SeqBefehl::Klang(..)
            | SeqBefehl::KlangSatz(..)
            | SeqBefehl::KlangParam(..)
            | SeqBefehl::NoteAn(..)
            | SeqBefehl::NoteAus(..)
            | SeqBefehl::Spielweise(..)
            | SeqBefehl::Sustain(..)
            | SeqBefehl::AlleNotenAus
            | SeqBefehl::SchrittReihe(..)
            | SeqBefehl::NotenAcht(..)
            | SeqBefehl::VelocityAcht(..)
            | SeqBefehl::RatchetReihe(..)
            | SeqBefehl::GeraetParam(..)
            | SeqBefehl::GeraetParamMaske { .. }
            | SeqBefehl::MixMaske { .. }
            | SeqBefehl::StimmeGainMaske { .. } => None,
        }
    }

    /// Ein Befehl an diesen Sequenzer, und an keinen anderen.
    ///
    /// Sie nimmt einen `&mut Sequenzer` und nicht `&mut self`: Genau
    /// deshalb gibt es sie. Was hier steht, kennt das Pult nicht und
    /// laesst sich deshalb auf jeden Sequenzer richten.
    fn seq_an(seq: &mut Sequenzer, befehl: SeqBefehl) -> Option<Abfall> {
        match befehl {
            SeqBefehl::Start => seq.starte(),
            SeqBefehl::Stop => seq.halte_an(),
            SeqBefehl::Bpm(bpm) => seq.setze_bpm(bpm),
            // Swing und Humanize sitzen im Sequenzer und nicht hier: Nur er hat den
            // Sample-Zähler, aus dem der Auslöser folgt.
            SeqBefehl::Swing(faktor) => seq.setze_swing(faktor),
            SeqBefehl::Humanize(ms, velocity) => {
                seq.setze_humanize(ms, velocity);
            }
            // Der verdrängte Clip geht denselben Weg wie ein verdrängter
            // Track: zurück an den Steuer-Thread. Freigeben ist hier verboten.
            SeqBefehl::Clip(stimme, puffer) => {
                return seq.setze_clip(stimme, puffer).map(Abfall::Track);
            }
            // Der Fader einer Stimme. Er sitzt im Sequenzer, nicht hier: Nur dort ist bekannt, welcher
            // Klang zu welcher Stimme gehört — und der Clip einer Stimme muss denselben Faktor bekommen
            // wie ihr gebauter Klang.
            SeqBefehl::StimmeGain(stimme, faktor) => {
                seq.setze_stimme_gain_hand(stimme, faktor);
            }
            // Der Gruppenpegel eines Beatgeräts in einem Eintrag: je Bit derselbe Weg wie `StimmeGain` — auch er
            // ist die Hand und hält bis zur nächsten Tafel gegen den Satz eines Musters.
            SeqBefehl::StimmeGainMaske {
                maske,
                faktor,
                fahrt_aus,
                griff,
            } => {
                // Das Ende eines Pegelzugs, dessen Tat die Pegelbahn eines Musters ausschaltet: Der Pegel gilt,
                // wenn er in die Zeile gehört, und die Pegelbahn dieses Musters ruht.
                if fahrt_aus.an() {
                    seq.lasse_pegel_los_mit_fahrt_aus(maske, faktor, fahrt_aus.platz());
                } else {
                    let mut m = maske;
                    while m != 0 {
                        let i = m.trailing_zeros() as usize;
                        m &= m - 1;
                        seq.setze_stimme_gain_hand(Stimme::von_index(i), faktor);
                    }
                }
                // Die Hand am Pegel: nach dem Wert, damit ein Punkt der Bahn zwischen zwei Befehlen den Wert der Hand
                // nicht überschreibt. Ohne `griff` nichts.
                if let Some(an) = griff {
                    seq.setze_pegel_griff(maske, an);
                }
            }
            SeqBefehl::Schritt(stimme, schritt, an) => {
                seq.setze_schritt(stimme, usize::from(schritt), an);
            }
            SeqBefehl::Leeren(slot) => seq.leere_platz(usize::from(slot)),
            SeqBefehl::PlatzKopie(von, nach) => {
                seq.kopiere_platz(usize::from(von), usize::from(nach))
            }
            // Erst der Platz, dann die Zahl - in dieser Reihenfolge und in demselben Block.
            SeqBefehl::Spurspeicher(kasten, anzahl) => {
                let alt = seq.tausche_spuren(kasten);
                seq.setze_stimmen_zahl(anzahl);
                return Some(Abfall::Spuren(alt));
            }
            SeqBefehl::Note(note) => seq.setze_bass_note(note),
            SeqBefehl::Platz(slot) => seq.waehle_platz(usize::from(slot)),
            SeqBefehl::Kettenglied(index, slot, wiederholungen) => {
                seq.setze_kettenglied(usize::from(index), slot, wiederholungen)
            }
            SeqBefehl::KettenLaenge(laenge) => seq.setze_ketten_laenge(usize::from(laenge)),
            SeqBefehl::SchrittNote(stimme, schritt, note) => {
                seq.setze_schritt_note(stimme, usize::from(schritt), note)
            }
            SeqBefehl::SchrittGate(schritt, gate) => {
                seq.setze_schritt_gate(usize::from(schritt), gate)
            }
            SeqBefehl::SchrittVelocity(stimme, schritt, wert) => {
                seq.setze_schritt_velocity(stimme, usize::from(schritt), wert)
            }
            // Ratchet und Choke sitzen im Sequenzer und nicht hier, aus demselben Grund wie
            // Swing: Nur er hat den Sample-Zähler und die Clips.
            SeqBefehl::SchrittRatchet(stimme, schritt, anzahl) => {
                seq.setze_schritt_ratchet(stimme, usize::from(schritt), anzahl)
            }
            // Die kompakten Reihen des Wiederaufbaus ab Spur 17: je eine feste Schleife ueber
            // dieselben Setter wie die Einzelbefehle - dieselben Wachen, keine Allokation,
            // keine Panik. Sechzehn bzw. acht Durchlaeufe je Befehl.
            SeqBefehl::SchrittReihe(stimme, bits) => {
                for schritt in 0..crate::audio::SCHRITTE {
                    seq.setze_schritt(stimme, schritt, (bits >> schritt) & 1 != 0);
                }
            }
            SeqBefehl::NotenAcht(stimme, ab, noten) => {
                for (k, note) in noten.into_iter().enumerate() {
                    seq.setze_schritt_note(stimme, usize::from(ab) + k, note);
                }
            }
            SeqBefehl::VelocityAcht(stimme, ab, werte) => {
                for (k, wert) in werte.into_iter().enumerate() {
                    seq.setze_schritt_velocity(stimme, usize::from(ab) + k, wert);
                }
            }
            SeqBefehl::RatchetReihe(stimme, bits) => {
                for schritt in 0..crate::audio::SCHRITTE {
                    let anzahl = ((bits >> (2 * schritt)) & 0b11) as u8 + 1;
                    seq.setze_schritt_ratchet(stimme, schritt, anzahl);
                }
            }
            SeqBefehl::Choke(stimme, gruppe) => seq.setze_choke(stimme, gruppe),
            // Der Steuer-Pfad hat schon geprueft; der Sequenzer klemmt trotzdem, weil ein
            // Index ausserhalb im Callback nicht stuerzen darf.
            SeqBefehl::StimmenZahl(n) => seq.setze_stimmen_zahl(n),
            SeqBefehl::Klang(s, art) => seq.setze_klang(s, art),
            SeqBefehl::KlangSatz(s, art, werte) => {
                // Ein Ringeintrag, ein Callback-Zeitpunkt: Kein Preset kann
                // zwischen Klangwechsel und Reglern halb sichtbar werden.
                seq.setze_klang(s, art);
                for (&param, &wert) in art.regler().iter().zip(werte.iter()) {
                    seq.setze_klang_param(s, param, wert);
                }
            }
            SeqBefehl::KlangParam(s, p, w) => seq.setze_klang_param(s, p, w),
            // Gerätewerte: nur speichern. Ein Wert aus dem Ring ist ein Live-Wert
            // (`seqGeraetParam`): Er gleitet über den Abstand der Werte.
            SeqBefehl::GeraetParam(s, index, wert) => seq.setze_geraet_param_live(s, index, wert),
            // Mehrere Spuren und die Hand: Greift die Hand, zuerst der Griff (die Zeile
            // beginnt am Wert der Fahrt), dann der Wert; lässt sie los, zuerst der Wert, dann
            // führt die Fahrt wieder.
            SeqBefehl::GeraetParamMaske {
                maske,
                index,
                wert,
                griff,
                fahrt_aus,
            } => {
                // Lässt die Hand einen Regler los, dessen Bahn die Tat ausschaltet, bleibt der Wert der Hand stehen
                // — zuerst der Griff, dann der Wert, auch ohne Zug davor.
                if griff == Some(false) && fahrt_aus.an() {
                    seq.lasse_los_mit_fahrt_aus(maske, index, wert, fahrt_aus.platz());
                } else {
                    if griff == Some(true) {
                        seq.setze_geraet_griff(maske, index, true);
                    }
                    seq.setze_geraet_param_maske(maske, index, wert);
                    // Sonst blendet die Fahrt beim Loslassen wieder ein.
                    if griff == Some(false) {
                        seq.setze_geraet_griff(maske, index, false);
                    }
                }
            }
            SeqBefehl::GeraetSatz(satz) => {
                seq.setze_geraet_satz(&satz);
                return Some(Abfall::Geraetesatz(satz));
            }
            // Klang je Muster: nur ein Zeigertausch; die alte Tafel fährt zurück.
            SeqBefehl::KlangTafel(tafel) => {
                return seq.setze_klang_tafel(tafel).map(Abfall::KlangTafel);
            }
            SeqBefehl::NoteAn(s, note, velo, instanz, silbe) => {
                seq.setze_silbe(silbe, 0);
                // Die Staerke als Faktor, wie im Raster: 127 ist voll.
                // Geteilt wird durch 127 und nicht durch 128, damit der
                // Hoechstwert wirklich 1,0 ergibt.
                let staerke = f32::from(velo) / 127.0;
                // Mit Nummer bekommt der Anschlag seine eigene Instanz — Akkorde und gleich hohe
                // ueberlappende Noten stehen dann nebeneinander.
                match instanz {
                    Some(nr) => seq.spiele_taste(s, note, staerke, nr),
                    None => seq.spiele_note(s, note, staerke),
                }
            }
            SeqBefehl::NoteAus(s, griff) => match griff {
                Some(g) => seq.beende_taste(s, g.note, g.instanz),
                None => seq.beende_note(s),
            },
            // Alles los, was die Klaviatur haelt — der Weg beim Verbindungsende. Feste
            // Schleife ueber den vorallokierten Pool, keine Allokation.
            SeqBefehl::AlleNotenAus => {
                let _ = seq.beende_alle_tasten();
                // Dieselbe Stelle lässt jede Hand am Regler los: Reisst die Verbindung im Zug,
                // führt die Fahrt wieder, statt für immer zu ruhen.
                seq.lasse_alle_griffe();
            }
            // Die Spielweise einer Spur. Reine Zustandsaenderung im Sequenzer: Klingende
            // Stimmen behalten ihre Haltung, erst der naechste Anschlag geht den neuen Weg.
            SeqBefehl::Spielweise(stimme, modus) => seq.setze_spielweise(stimme, modus),
            SeqBefehl::Sustain(stimme, gehalten) => seq.setze_sustain(stimme, gehalten),
            // Der Kanalzug einer Stimme. Er sitzt im Sequenzer und nicht hier, aus demselben
            // Grund wie ihr Fader: Nur dort ist bekannt, welcher Klang zu welcher Stimme
            // gehoert.
            SeqBefehl::StimmeEq(stimme, band, faktor) => {
                seq.setze_stimme_eq(stimme, band, faktor);
            }
            SeqBefehl::StimmeFilter(stimme, stellung, guete) => {
                seq.setze_stimme_filter(stimme, stellung, guete);
            }
            SeqBefehl::StimmeFilterTyp(stimme, art) => {
                seq.setze_stimme_filter_art(stimme, art);
            }
            // Das Effektpaar der Stimmen. Weitergereicht wie jeder Stimmenbefehl: Was der
            // Sequenzer selbst haelt, stellt der Sequenzer selbst.
            SeqBefehl::StimmenFx {
                typ,
                zeit_s,
                laenge,
                daempfung,
            } => seq.setze_stimmen_fx(typ, zeit_s, laenge, daempfung),
            SeqBefehl::StimmeSend(stimme, send) => {
                seq.setze_stimme_send(stimme, send);
            }
            // Der Mix: Was der Sequenzer selbst hält, stellt der Sequenzer selbst.
            SeqBefehl::Mix(befehl) => seq.mix_befehl(befehl),
            // Ein Zug der Mixerseite über mehrere Spuren: je Bit derselbe Weg.
            SeqBefehl::MixMaske { maske, was, wert } => {
                let mut m = maske;
                while m != 0 {
                    let i = m.trailing_zeros() as usize;
                    m &= m - 1;
                    seq.mix_befehl(was.befehl(Stimme::von_index(i), wert));
                }
            }
            // Die Tonhöhe des Clips einer Stimme. Im Sequenzer, weil nur er den Clip hält —
            // und weil der Offline-Render denselben Setter ruft.
            SeqBefehl::ClipTonhoehe(stimme, halbtoene) => {
                seq.setze_clip_tonhoehe(stimme, halbtoene);
            }
            SeqBefehl::AutomationSetzen(a) => seq.setze_automation(a),
            // Die drei aus [`Self::seq_befehl`] kommen hier nie an.
            // Ein Auffangarm (`_ =>`) stuende hier nicht: Er
            // verschluckte jeden kuenftigen Befehl stillschweigend.
            SeqBefehl::Angleichen { .. }
            | SeqBefehl::GainDb(_)
            | SeqBefehl::Ziel(_)
            | SeqBefehl::Transfer(..) => {}
        }
        None
    }

    /// Nur lesender Blick auf ein Deck, für die Telemetrie.
    pub fn deck(&self, d: DeckId) -> &Deck {
        &self.decks[d.index()]
    }
    pub(super) fn transfer_stamp(&self, d: DeckId) -> u64 {
        self.transfer_stamp[d.index()]
    }

    /// Pegelanzeige eines Decks, hinter dem Kanalfader.
    pub fn deck_pegel(&self, d: DeckId) -> &Pegelmesser {
        &self.deck_pegel[d.index()]
    }

    /// Pegelanzeige eines Decks, vor dem Kanalfader.
    pub fn deck_pegel_vor_fader(&self, d: DeckId) -> &Pegelmesser {
        &self.deck_pegel_vor[d.index()]
    }

    /// Was der Kanalzug dieses Decks wirklich anlegt: `(fader, crossfader, send)` als die Werte der drei Glaetter,
    /// mit denen die Mischschleife zuletzt gerechnet hat - nicht ihr Ziel und nicht der Spiegel der Hand. Schreibt eine
    /// Zeitlinie den Fader oder Send, steht hier ihr Wert. Der Crossfader-Faktor traegt Kurve und Zuweisung schon (der
    /// Steuerpfad rechnet sie, hier wird nur gerampt).
    #[inline]
    pub fn kanal_wirksam(&self, d: DeckId) -> Option<(f32, f32, f32)> {
        let i = d.index();
        match (self.fader.get(i), self.xfade.get(i), self.deck_send.get(i)) {
            (Some(f), Some(x), Some(s)) => Some((f.wert(), x.wert(), s.wert())),
            _ => None,
        }
    }

    /// Pegelanzeige der Summe.
    pub fn master_pegel(&self) -> &Pegelmesser {
        &self.master_pegel
    }

    pub fn stereo_stand(&self) -> super::dsp::StereoStand {
        self.stereo_messung.stand()
    }

    pub fn master_messung(&self) -> Mastermessung {
        self.master_messung
    }

    /// Messung hinter der eigenen Cue-Ausgangsstufe.
    pub fn cue_messung(&self) -> Mastermessung {
        self.cue_messung
    }

    /// Messung hinter der eigenen Booth-Ausgangsstufe.
    pub fn booth_messung(&self) -> Mastermessung {
        self.booth_messung
    }

    /// Pegelanzeige des Cue-Busses.
    pub fn cue_pegel(&self) -> &Pegelmesser {
        &self.cue_pegelmesser
    }

    /// Ob der Testton gerade gewünscht ist.
    pub fn testton_an(&self) -> bool {
        self.testton.an
    }

    /// Füllt einen Ausgabepuffer.
    ///
    /// `aus` ist verschachtelt (Frame für Frame, je `kanaele` Werte).
    /// Bei genau zwei Kanälen wird echtes Stereo ausgegeben, sonst bekommt
    /// jeder Kanal die Summe beider Seiten.
    #[cfg(test)]
    pub fn rendere(&mut self, aus: &mut [f32], kanaele: usize) {
        self.rendere_mit_bussen_ereignissen(aus, kanaele, None, None, None);
    }

    /// Füllt Ausgabepuffer und Cue-Block.
    ///
    /// Der schmale Weg für alles, was den Booth nicht braucht — Tests und der
    /// Aufbau ohne dritten Bus. Er ruft
    /// [`Mixer::rendere_mit_bussen_ereignissen`] mit `booth = None`; eine
    /// zweite Rechnung gibt es hier nicht.
    #[cfg(test)]
    pub fn rendere_mit_cue(&mut self, aus: &mut [f32], kanaele: usize, cue: Option<&mut [f32]>) {
        self.rendere_mit_bussen_ereignissen(aus, kanaele, cue, None, None);
    }

    /// Füllt Ausgabepuffer, Cue-Block und Booth-Block.
    ///
    /// `cue` und `booth` sind stereo verschachtelt und müssen je `2 · frames` Werte
    /// fassen. Der Aufrufer besitzt sie — der Callback legt sie beim Aufbau des
    /// Streams an, weil eine Allokation hier verboten wäre.
    pub(crate) fn rendere_mit_bussen_ereignissen(
        &mut self,
        aus: &mut [f32],
        kanaele: usize,
        cue: Option<&mut [f32]>,
        booth: Option<&mut [f32]>,
        mut ereignisse: Option<&mut EreignisEmpfaenger>,
    ) {
        self.stereo_messung.leeren();
        let mut cue_ziel = cue;
        let mut booth_ziel = booth;
        if kanaele == 0 {
            self.ear_sources.finish(0);
            if let Some(h) = &mut self.aufnahme_herkunft {
                h.beginne_block(0);
            }
            aus.fill(0.0);
            // Ohne `as_deref_mut`, anders als weiter unten: Die beiden Ziele werden hier
            // danach nicht mehr gebraucht und dürfen wandern.
            if let Some(c) = cue_ziel {
                c.fill(0.0);
            }
            if let Some(b) = booth_ziel {
                b.fill(0.0);
            }
            return;
        }

        let frames = aus.len() / kanaele;
        // Die Quellen der Live-Ansichten, einmal je Block; ohne Zuschauer ein Laden und zwei Vergleiche.
        let live = self.live_beginnen(ereignisse.as_ref().map(|plan| plan.block_start()), frames);
        if let Some(h) = &mut self.aufnahme_herkunft {
            h.beginne_block(frames);
        }
        // Die Uhr der ruhenden Bahnen: je Block und für jeden Sequenzer, vor der Ruhe darunter — sonst zählte die Frist
        // einer Ruhe in der Stille nicht. Eine Addition je Sequenzer, kein Klang.
        let block = u32::try_from(frames).unwrap_or(u32::MAX);
        self.sequenzer.ruhe_uhr_vor(block);
        for seq in self.sequenzer_deck.iter_mut().flatten() {
            seq.ruhe_uhr_vor(block);
        }
        // Gerechnet wird, sobald es einen Cue-Weg gibt — nicht erst, wenn auch der Puffer
        // passt. Hinge das Rechnen an der Puffergrösse, stünden die beiden Cue-Rampen bei
        // einem zu kurzen Block still, während `alles_ruht` (das nur `cue_aktiv` kennt)
        // sie für laufend hielte.
        let cue_an = self.cue_aktiv;
        // Und dasselbe für den Booth, aus demselben Grund.
        let booth_an = self.booth_aktiv;

        // Ausgeklungene Stille: nichts rechnen, nur nullen — die Anzeigen
        // müssen trotzdem abfallen, sonst bleiben sie stehen.
        let hat_geplante_ereignisse = ereignisse
            .as_ref()
            .is_some_and(|plan| plan.hat_ereignisse());
        if !hat_geplante_ereignisse && self.alles_ruht() {
            self.ear_sources.finish(frames);
            if live.is_some() {
                self.live_beenden(frames);
            }
            if let Some(h) = &mut self.aufnahme_herkunft {
                h.stille();
            }
            self.stereo_messung.stille(frames);
            aus.fill(0.0);
            if let Some(c) = cue_ziel.as_deref_mut() {
                c.fill(0.0);
            }
            if let Some(b) = booth_ziel.as_deref_mut() {
                b.fill(0.0);
            }
            // Nur Tests: Die Ruhe gibt Nullen aus, und der Rekorder trägt sie nach.
            #[cfg(test)]
            self.notiere_ruhe(frames);
            self.messe(
                &Blockpegel::still(),
                &Blockpegel::still(),
                Summenpegel::still(),
                Summenpegel::still(),
                frames,
            );
            // Auch in der Ruhe räumt der Schnitt-Spieler veraltete Blöcke vom Ring, sonst kann
            // der Renderer nach einem Sprung im Stand nichts vorfüllen.
            self.schnitt.raeume_veraltete();
            self.schnitt.melde();
            for griffe in &mut self.griffe {
                griffe.stille(frames);
            }
            return;
        }

        let block_start = ereignisse.as_ref().map_or(0, |plan| plan.block_start());
        for griffe in &mut self.griffe {
            griffe.beginne_block(block_start);
        }

        // Welche Kanäle stehen: einmal je Block gefragt, nie je Frame. Ein stehender Kanal gibt Stille und ändert nichts
        // an seinem Zustand ([`Mixer::kanal_steht`]) — die Schleife unten betritt ihn nicht.
        let beruehrt = match ereignisse.as_deref_mut() {
            Some(plan) if hat_geplante_ereignisse => plan.beruehrte_kanaele(),
            _ => 0,
        };
        #[cfg(test)]
        let beruehrt = if hat_geplante_ereignisse
            && super::blockprobe::alt(super::blockprobe::ALT_ALLE_WACH)
        {
            u16::MAX
        } else {
            beruehrt
        };
        let stehend_wirklich = self.stehende_kanaele();
        let stehend = stehend_wirklich & !beruehrt;
        #[cfg(test)]
        super::blockprobe::trage_ein(|a| {
            a.geweckte_kanaele += (stehend_wirklich & beruehrt).count_ones();
        });
        self.live_grenze_setzen(stehend_wirklich);
        #[cfg(test)]
        {
            self.uebersprungen += u64::from(stehend.count_ones());
        }
        // Welche Kanäle den Blockweg nehmen: einmal je Block, ein Bit je Kanal. Ihr Zug wird am Anfang jedes
        // Teilblocks Stufe für Stufe gerechnet ([`kanalblock`]); die Schleife unten addiert nur noch, was er
        // bereitgelegt hat.
        let blockweg = self.kanalblock_maske(stehend, beruehrt);

        // Zwei Abgriffe je Kanal: vor und hinter dem Fader.
        let mut vor_fader = Blockpegel::still();
        let mut nach_fader = Blockpegel::still();
        let mut master = Summenpegel::still();
        // Der Cue-Bus wird wie die Summe gemessen.
        let mut cue_summe = Summenpegel::still();
        // Wie weit der Cue-Block schon beschrieben ist, in Werten (nicht
        // Frames): Er ist immer stereo, auch wenn das Gerät es nicht ist.
        let mut cue_index = 0usize;
        // Dasselbe für den Booth-Block. Ein eigener Zähler und nicht derselbe: Die zwei
        // Busse können verschieden weit kommen — einer davon läuft, der andere nicht.
        let mut booth_index = 0usize;

        // Einmal je Block die Filterzustände von Denormals befreien. Ohne das steigt die
        // Rechenzeit nach dem Ausklingen eines Decks an, obwohl längst Stille herrscht.
        for kanaele_eines_decks in self.eq.iter_mut() {
            for iso in kanaele_eines_decks.iter_mut() {
                iso.saeubere();
            }
        }
        for f in self.filter.iter_mut() {
            f.saeubere();
        }
        self.sequenzer.saeubere();
        self.satt.saeubere();
        self.satt_vorschau.saeubere();
        for folge in &mut self.effektfolgen {
            folge.saeubere();
        }
        for seq in self
            .sequenzer_deck
            .iter_mut()
            .take(self.aktive_kanaele)
            .flatten()
        {
            seq.saeubere();
        }
        // Deck-Sequenzer hinter der Kanalzahl: Der Mixer betritt sie nicht. Eine Maske je Block (ein Bit je Deck)
        // sagt, wessen Folgen noch klingen; nur diese werden je Frame mit Stille gespeist - derselbe Weg wie bei
        // `effektfolgen[aktive_kanaele..]` der Deckkanaele.
        let mut seq_jenseits: u16 = 0;
        for (i, seq) in self
            .sequenzer_deck
            .iter_mut()
            .enumerate()
            .skip(self.aktive_kanaele)
        {
            if let Some(seq) = seq.as_deref_mut()
                && !seq.effektfolgen_ruhen()
            {
                seq.effektfolgen_saeubern();
                seq_jenseits |= 1u16 << (i & 15);
            }
        }

        // Bei Planunterlauf laufen bereits klingende Stimmen und alle uebrigen
        // Legacy-Quellen weiter; erfundene neue Ereignisse gibt es nicht.
        if let Some(plan) = ereignisse.as_ref() {
            plan.fuer_jede_aktive_adresse(|adresse| self.halte_legacy_zeitlinie(adresse));
            // Die Lage im Takt für Takttor, Bewegungen und Geräte: einmal je Block und Sequenzer.
            plan.fuer_jede_lage(|adresse, epoche, frame, anker| {
                if let Some(seq) = self.sequenzer_an_adresse(adresse) {
                    seq.lage_der_zeitlinie(epoche, frame, anker);
                }
            });
        }
        self.sequenzer.lage_des_rasters();
        for seq in self.sequenzer_deck.iter_mut().flatten() {
            seq.lage_des_rasters();
        }
        // Welche Epoche darf Audioclips starten: genau die, die in diesem Block an der Adresse der Bank klingt. Ein
        // Wert je Block aus dem Snapshot der Ereignisleitung, keine Suche je Frame.
        let (clip_epoche, clip_auftrag) =
            match (ereignisse.as_ref(), self.zeitlinien_clips.adresse()) {
                (Some(plan), Some(adresse)) => {
                    (plan.aktive_epoche(adresse), plan.aktueller_auftrag(adresse))
                }
                _ => (0, 0),
            };
        self.zeitlinien_clips.beginne_block(clip_epoche);
        self.zeitlinien_clips.sieh_auftrag(clip_auftrag);
        // Dasselbe je Deckbank: nur Spieler mit Bank fragen die Leitung, höchstens sechzehn feste Suchen.
        for spieler in self.deck_clips.iter_mut() {
            let (epoche, auftrag) = match (ereignisse.as_ref(), spieler.adresse()) {
                (Some(plan), Some(adresse)) => {
                    (plan.aktive_epoche(adresse), plan.aktueller_auftrag(adresse))
                }
                _ => (0, 0),
            };
            spieler.beginne_block(epoche);
            spieler.sieh_auftrag(auftrag);
        }

        // Die Deckwerte schreibt jeder Frame, bevor er sie liest; genullt werden sie nur, solange ein Abgriff läuft.
        let mut transfer_voices = [0.0; super::MAX_STIMMEN];
        let mut deck_sequence = [[0.0f32; 2]; MAX_KANAELE];
        let live_kanaele = live.unwrap_or(0);
        let mut live_werte: liveabgriff::Kanalwerte = [(0.0, 0.0); MAX_KANAELE];
        let mut bloecke = aus.chunks_exact_mut(kanaele);
        for (sample_offset, frame) in (&mut bloecke).enumerate() {
            #[cfg(test)]
            super::blockprobe::neuer_frame();
            // Der Blockweg: am Anfang jedes Teilblocks die Kanäle der Maske für ihn rechnen. Eine Division mit Rest durch
            // eine Zweierpotenz und ein Vergleich je Frame.
            let teilframe = sample_offset % kanalblock::TEIL;
            if blockweg != 0 && teilframe == 0 {
                self.kanalbloecke_rechnen(
                    blockweg,
                    frames - sample_offset,
                    cue_an,
                    &mut vor_fader,
                    &mut nach_fader,
                );
            }
            #[cfg(test)]
            let uhr = super::blockprobe::takt();
            if let Some(plan) = ereignisse.as_deref_mut() {
                self.ereignis_frame = plan.block_start().wrapping_add(sample_offset as u64);
                plan.wende_an(sample_offset as u32, |adresse, generation, event, ziel| {
                    #[cfg(test)]
                    let (art, beginn) = (
                        super::blockprobe::ereignisart(&event),
                        std::time::Instant::now(),
                    );
                    self.wende_ereignis_an(adresse, generation, event, ziel);
                    #[cfg(test)]
                    super::blockprobe::ereignis(art, beginn);
                });
            }
            #[cfg(test)]
            super::blockprobe::abschnitt(super::blockprobe::A_EREIGNISSE, uhr);
            let herkunft_neutral = self.aufnahme_herkunft.is_some()
                && !hat_geplante_ereignisse
                && self.herkunft_nur_schnitt(stehend);
            let ton = if self.testton.ruht() {
                0.0
            } else {
                self.testton.naechstes()
            };

            // Der Sequenzer gibt zwei Seiten. Ohne Stereostimme, Pan und Hall sind sie Bit für Bit gleich.
            let transfer_active = !self.transfer_taps.idle();
            self.transfer_taps.begin();
            let (beat_raw_l, beat_raw_r) = if self.transfer_taps.needs(255) {
                self.sequenzer
                    .naechstes_stereo_mit_spuren(Some(&mut transfer_voices))
            } else {
                self.sequenzer.naechstes_stereo()
            };
            // Hat ein gerechneter Sequenzer angeschlagen, prüft das Ende des Frames das gemeinsame Livebudget.
            let mut live_zuwachs = self.sequenzer.live_zuwachs();
            #[cfg(test)]
            let uhr = super::blockprobe::takt();
            let beat_gain = self.seq_gain.naechstes();
            // Eine Stimme, die auf ein Deck übertragen ist, hat dessen Fader und nicht den Hörpegel.
            self.transfer_taps.capture(255, &transfer_voices, 1.0);
            // Die Griffe des Studios: Ohne Griff gehen beide Werte Bit für Bit hindurch.
            let (beat_l, beat_r) = self.griffe[GRIFF_STUDIO].schritt(beat_raw_l, beat_raw_r);
            if let Some(spitze) = &mut self.studio_spitze {
                *spitze = spitze.max(beat_l.abs()).max(beat_r.abs());
            }
            // Erst der Griff, dann der Hörpegel, und der nur für die Summe: Er macht leise, was man hier hört. Ein
            // Kanal, der den Sequenzer führt, bekommt ihn unten in voller Stärke unter seinen Fader.
            let (hoer_l, hoer_r) = self.satt.schritt(beat_l * beat_gain, beat_r * beat_gain);
            // Quellsequenzer vor den Zielkanälen: auch P → A hat denselben Frame.
            if transfer_active {
                deck_sequence.fill([0.0; 2]);
                for (i, value) in deck_sequence
                    .iter_mut()
                    .enumerate()
                    .take(self.aktive_kanaele)
                {
                    if let Some(seq) = self.sequenzer_deck[i].as_deref_mut() {
                        let wechsel = self.seq_deck_wechsel[i].naechstes();
                        let (raw_l, raw_r) = if self.transfer_taps.needs(i as u8) {
                            seq.naechstes_stereo_mit_spuren(Some(&mut transfer_voices))
                        } else {
                            seq.naechstes_stereo()
                        };
                        live_zuwachs |= seq.live_zuwachs();
                        self.transfer_taps
                            .capture(i as u8, &transfer_voices, wechsel);
                        let start = self.seq_deck_wechsel_start[i];
                        self.seq_deck_letzter[i] = [
                            start[0] * (1.0 - wechsel) + raw_l * wechsel,
                            start[1] * (1.0 - wechsel) + raw_r * wechsel,
                        ];
                    }
                    if self.sequenzer_deck[i].is_some() || !self.seq_deck_anteil[i].ruht() {
                        let anteil = self.seq_deck_anteil[i].naechstes();
                        let letzter = self.seq_deck_letzter[i];
                        *value = [letzter[0] * anteil, letzter[1] * anteil];
                    }
                }
            }
            // Der Schnitt kommt fertig gemischt aus seinen Blöcken.
            let (schnitt_l, schnitt_r) = self.schnitt.naechstes();
            #[cfg(test)]
            self.notiere(Abgriffstelle::SchnittAusgang, 0, schnitt_l, schnitt_r);
            // Die Blende zwischen den beiden Quellen. Ein Glätterschritt je Frame, unabhängig
            // von der Kanalzahl.
            let mut a = self.seq_anteil.naechstes();

            // Ist die Blende unten und zeigt der Sollwert woandershin,
            // wird der Kanal jetzt umgestellt und wieder eingeblendet. Das
            // ist der zweite Halbschritt jedes Wechsels; er kostet zwei
            // Vergleiche je Frame und macht dafür jeden Sonderfall
            // überflüssig — Summe → Kanal, Kanal → Summe und Kanal →
            // Kanal laufen durch dieselbe Zeile.
            if a <= 1e-4 && self.seq_ziel_kanal != self.seq_ziel {
                self.seq_ziel_kanal = self.seq_ziel;
                if self.seq_ziel.is_some() {
                    self.seq_anteil.setze_ziel(1.0);
                }
            }

            // Geprüft wird auch gegen `aktive_kanaele` und nicht nur auf `is_some`. Ist der
            // Kanal abgeschaltet, fällt der Beat auf die Summe zurück und kommt in seinen
            // Kanal zurück, sobald die Kanäle wieder da sind.
            let seq_im_kanal = self
                .seq_ziel_kanal
                .is_some_and(|z| usize::from(z) < self.aktive_kanaele);
            if !seq_im_kanal {
                a = 0.0;
            }

            // Was der Kanal an Beat dazubekommt, verliert die Summe.
            let gegen = 1.0 - a;
            let beat_summe_l = hoer_l * gegen;
            let beat_summe_r = hoer_r * gegen;
            // Der globale Weg enthält seinen direkten Anteil und gegebenenfalls
            // den tatsächlich gerechneten Zielkanal. Keine Sollgain-Näherung.
            let mut ear_global = (beat_summe_l, beat_summe_r);
            self.ear_sources.frame(
                super::ohr::quellen::CUT,
                sample_offset,
                schnitt_l,
                schnitt_r,
            );
            // Das Mikrofon als vierter Summand, an derselben Stelle wie Testton, Sequenzer
            // und Schnitt: hinter dem Crossfader, vor Master-Kette und Effekt-Slot. Damit
            // wirkt der Summenregler darauf, und Booth wie Cue greifen es an ihren Punkten mit
            // ab.
            let (mikro_l, mikro_r, mikro_cue_l, mikro_cue_r) = self.mithoerer.naechstes();
            // Die Audioclips der globalen Zeitlinie gehen wie der Schnitt fertig gemischt in die Summe: Sie sind
            // Arrangementinhalt, kein Kanal. Ohne klingenden Clip ein Vergleich und `(0, 0)`.
            let (zeitlinie_l, zeitlinie_r) = self.zeitlinien_clips.naechstes();
            let mut summe_l = ton + beat_summe_l + schnitt_l + mikro_l + zeitlinie_l;
            let mut summe_r = ton + beat_summe_r + schnitt_r + mikro_r + zeitlinie_r;
            // Die zweite Summe: der Effekt-Bus. Sie beginnt bei genau demselben Wert wie
            // die Summe — Testton, Sequenzer und Schnitt gehen am Kanalzug vorbei und haben
            // deshalb keinen eigenen Send, so wie sie keinen PFL-Schalter haben.
            let mut fx_l = summe_l;
            let mut fx_r = summe_r;
            // Der Cue-Bus dieses Frames. Er beginnt bei null, nicht bei der Summe: Testton,
            // Sequenzer und Schnitt gehen am Kanalzug vorbei und haben deshalb keinen
            // PFL-Schalter.
            let mut cue_l = mikro_cue_l;
            let mut cue_r = mikro_cue_r;

            // Nur die aktiven Kanäle. Ein ruhender wird nicht betreten — das ist der ganze
            // Trick, mit dem 16 mögliche Kanäle nichts kosten, solange zwei laufen.
            for folge in &mut self.effektfolgen[self.aktive_kanaele..] {
                if !folge.ruht() {
                    let _ = folge.schritt(0.0, 0.0);
                }
            }
            // Dasselbe fuer die Stimmen-Effektfolgen der Deck-Sequenzer hinter der Kanalzahl.
            if seq_jenseits != 0 {
                for (i, seq) in self.sequenzer_deck.iter_mut().enumerate() {
                    if (seq_jenseits >> (i & 15)) & 1 != 0
                        && let Some(seq) = seq.as_deref_mut()
                    {
                        seq.effektfolgen_mit_stille();
                    }
                }
            }
            // Deckclips hinter der Kanalzahl laufen ungehört weiter wie ein Abspielkopf, statt einzufrieren und den
            // Mixer nie ruhen zu lassen. Ruhend kostet jeder Platz einen Vergleich.
            for spieler in self.deck_clips.iter_mut().skip(self.aktive_kanaele) {
                if !spieler.ruht() {
                    let _ = spieler.naechstes();
                }
            }
            for (i, sequence) in deck_sequence
                .iter_mut()
                .enumerate()
                .take(self.aktive_kanaele)
            {
                // Ein stehender Kanal rechnet nicht. Er gäbe Stille — Trim, Isolator, Filter, Insert-Slot, Fader, Crossfader
                // und Send eines Decks, das nichts spielt, rechnen aus Nullen Nullen und lassen jeden Zustand, wo er ist —, und
                // zur Summe, zum Cue und zu den Pegelmessern trüge er null bei (`x + 0.0` ist hier nie `-0.0`: Die Summen beginnen
                // bei `+0.0`).
                if (stehend >> (i & 15)) & 1 != 0 {
                    // Nur Tests: Der Rekorder bekommt die Nullen, die der Kanal gegeben hätte.
                    #[cfg(test)]
                    {
                        self.notiere(Abgriffstelle::VorKanalfx, i, 0.0, 0.0);
                        self.notiere(Abgriffstelle::NachFader, i, 0.0, 0.0);
                    }
                    continue;
                }
                // Ein Kanal im Blockweg: Sein Zug ist für diesen Frame schon gerechnet, Pegel und Abgriffe
                // eingetragen. Hier geht er nur in die Summen — dieselben Summanden an derselben Stelle der Reihenfolge.
                if (blockweg >> (i & 15)) & 1 != 0 {
                    let [lx, rx, lxs, rxs] = self.kanalblock.wert(i, teilframe);
                    if cue_an && self.pfl[i] {
                        let [vl, vr] = self.kanalblock.vor(i, teilframe);
                        cue_l += vl;
                        cue_r += vr;
                    }
                    summe_l += lx;
                    summe_r += rx;
                    fx_l += lxs;
                    fx_r += rxs;
                    continue;
                }
                // Der Abspielkopf läuft immer. Auch wenn der Sequenzer diesen Kanal führt und
                // das Ergebnis gleich verworfen wird: Bliebe er stehen, fiele ein laufender Track
                // beim Zurückschalten aus dem Takt.
                let (deck_l, deck_r) = self.decks[i].naechster_frame();
                let (deck_l, deck_r) =
                    if self.sequenzer_deck[i].is_some() || !self.seq_deck_anteil[i].ruht() {
                        if !transfer_active {
                            if let Some(seq) = self.sequenzer_deck[i].as_deref_mut() {
                                let wechsel = self.seq_deck_wechsel[i].naechstes();
                                let (seq_l, seq_r) = seq.naechstes_stereo();
                                let start = self.seq_deck_wechsel_start[i];
                                self.seq_deck_letzter[i] = [
                                    start[0] * (1.0 - wechsel) + seq_l * wechsel,
                                    start[1] * (1.0 - wechsel) + seq_r * wechsel,
                                ];
                                live_zuwachs |= seq.live_zuwachs();
                            }
                            let anteil = self.seq_deck_anteil[i].naechstes();
                            let letzter = self.seq_deck_letzter[i];
                            *sequence = [letzter[0] * anteil, letzter[1] * anteil];
                        }
                        let anteil = self.seq_deck_anteil[i].wert();
                        // Der Deck-Sequenzer führt zwei Seiten in den Kanalzug seines Decks.
                        let eigener = *sequence;
                        (
                            deck_l * (1.0 - anteil) + eigener[0],
                            deck_r * (1.0 - anteil) + eigener[1],
                        )
                    } else {
                        (deck_l, deck_r)
                    };

                // Ein Vergleich je Kanal und Frame: Der Kanal kreuzt zwischen seinem Deck und dem
                // Sequenzer. Alles danach — Trim, Isolator, Filter, Fader, Crossfader, beide
                // Pegelabgriffe und der PFL-Abgriff — sieht keinen Unterschied und braucht keine
                // Zeile.
                let (roh_l, roh_r) = if self.seq_ziel_kanal.is_some_and(|z| usize::from(z) == i) {
                    (deck_l * gegen + beat_l * a, deck_r * gegen + beat_r * a)
                } else {
                    (deck_l, deck_r)
                };

                // Die Audioclips der Deckzeitlinie gehen in den Kanal ihres Decks, vor Trim, Isolator, Filter,
                // Fader und Crossfader — anders als die globalen, die fertig gemischt in die Summe gehen. Ohne Bank
                // ein Vergleich und `(0, 0)`.
                let (roh_l, roh_r) = match self.deck_clips.get_mut(i) {
                    Some(spieler) if !spieler.ruht() => {
                        let (cl, cr) = spieler.naechstes();
                        (roh_l + cl, roh_r + cr)
                    }
                    _ => (roh_l, roh_r),
                };

                let (roh_l, roh_r) = self.transfer_taps.mix(i, (roh_l, roh_r));

                // Der Trim: eine Multiplikation je Seite, vor dem Isolator. Der Rampenschritt wird
                // — wie die Bandfaktoren gleich darunter — genau einmal je Frame gezogen; zwei
                // Aufrufe liessen den linken Kanal doppelt so schnell rampen wie den rechten.
                let t = self.trim[i].naechstes();
                let (roh_l, roh_r) = (roh_l * t, roh_r * t);

                // Die drei Bandfaktoren einmal je Frame rampen — nicht je
                // Kanal, sonst liefe der linke doppelt so schnell wie der rechte.
                let g_tief = self.eq_gain[i][Band::Tief.index()].naechstes();
                let g_mitte = self.eq_gain[i][Band::Mitte.index()].naechstes();
                let g_hoch = self.eq_gain[i][Band::Hoch.index()].naechstes();

                // Die Weiche ist ein Allpass mit flachem Betrag, aber mit einer Phase, die bei 1
                // kHz um 26° und im Bass um mehr als 160° vom Eingang abweicht. Stehen alle drei
                // Faktoren exakt auf 1,0 (die Vorgabe), gleitet die Blende auf 0, und der Eingang
                // geht Wort für Wort vorbei; sobald einer abweicht, fährt sie auf 1.
                let neutral = g_tief == 1.0 && g_mitte == 1.0 && g_hoch == 1.0;
                self.eq_blende[i].setze_ziel(if neutral { 0.0 } else { 1.0 });
                let blende = self.eq_blende[i].naechstes();

                // Gerechnet wird immer — die Zustände bleiben warm, auch solange die Blende null
                // ist.
                let [eq_links, eq_rechts] = &mut self.eq[i];
                let (iso_l, iso_r) = Isolator::schritt_stereo(
                    eq_links, eq_rechts, roh_l, roh_r, g_tief, g_mitte, g_hoch,
                );
                // Der Glätter rastet exakt auf 0 und auf 1 ein (`dsp/gain.rs`).
                let (eq_l, eq_r) = if blende <= 0.0 {
                    (roh_l, roh_r)
                } else if blende >= 1.0 {
                    (iso_l, iso_r)
                } else {
                    (
                        roh_l + (iso_l - roh_l) * blende,
                        roh_r + (iso_r - roh_r) * blende,
                    )
                };
                let (l, r) = self.filter[i].schritt(eq_l, eq_r);
                #[cfg(test)]
                self.notiere(Abgriffstelle::VorKanalfx, i, l, r);

                // Der Insert-Slot dieses Kanals — hinter Isolator und Filter, vor dem
                // Pegelabgriff. Damit zeigt die Kanalanzeige, was der Slot macht, und der Fader
                // faehrt ihn mit herunter.
                let (l, r) = self.kanalfx[i].schritt(l, r);
                let (l, r) = self.effektfolgen[i].schritt(l, r);

                // Der Pegel vor dem Fader: hinter Trim, Isolator und Filter, aber ohne den
                // Fader.
                vor_fader.nimm(i, l, r);

                // Und genau hier greift der Cue ab: an demselben Punkt, den der Pegel vor dem
                // Fader zeigt. Summiert wird ohne Normierung — vier gedrückte PFL-Tasten sind vier
                // addierte Signale, wie an jedem Pult.
                if cue_an && self.pfl[i] {
                    cue_l += l;
                    cue_r += r;
                }

                // Der Kanalfader.
                let f = self.fader[i].naechstes();
                let (l, r) = (l * f, r * f);

                // Und der Pegel hinter dem Fader, weiterhin vor dem Crossfader. Nur so sieht
                // man an ihr, dass ein Kill wirkt.
                nach_fader.nimm(i, l, r);

                let x = self.xfade[i].naechstes();
                if self.seq_ziel_kanal.is_some_and(|z| usize::from(z) == i) && a > 0.0 {
                    ear_global.0 += l * x;
                    ear_global.1 += r * x;
                } else if self.sequenzer_deck[i].is_some() || !self.seq_deck_anteil[i].ruht() {
                    self.ear_sources.frame(1 + i, sample_offset, l * x, r * x);
                }
                summe_l += l * x;
                summe_r += r * x;
                if (live_kanaele >> (i & 15)) & 1 != 0 {
                    live_werte[i & 15] = (l * x, r * x);
                }
                #[cfg(test)]
                self.notiere(Abgriffstelle::NachFader, i, l * x, r * x);

                // Der Effekt-Send dieses Kanals, post-Fader und post-Crossfader — genau der
                // Wert, der eine Zeile darüber in die Summe geht. Ein Glätterschritt und zwei
                // Multiplikationen je Kanal und Frame.
                let s = self.deck_send[i].naechstes();
                fx_l += l * x * s;
                fx_r += r * x * s;
            }

            // Das gemeinsame Livebudget: Alle Sequenzer dieses Frames sind gerechnet. Nur nach einem Anschlag wird
            // gezählt, und nur über der Grenze gibt jemand ab — im nächsten Frame klingt dann schon die Blende.
            if live_zuwachs || self.live_pruefen {
                self.live_budget_pruefen();
            }
            if live.is_some() {
                self.live_frame(&mut live_werte, (beat_l, beat_r), blockweg, teilframe);
            }
            #[cfg(test)]
            let uhr = super::blockprobe::abschnitt(super::blockprobe::A_KANAELE, uhr);

            self.ear_sources.frame(
                super::ohr::quellen::GLOBAL,
                sample_offset,
                ear_global.0,
                ear_global.1,
            );
            (summe_l, summe_r) = self.master_kette.vor_effekt(summe_l, summe_r);

            // Der Effekt-Slot: Send/Return nach dem Crossfader und vor dem
            // Summenregler. Am Deck säse er falsch — dort bräche die Fahne
            // ab, sobald das Deck stoppt, und genau davon lebt der Übergang.
            let send = self.fx_send.naechstes();
            if let Some(h) = &mut self.aufnahme_herkunft {
                h.merke_fx(send);
            }
            // Was nicht gewählt ist, hört Stille: So läuft eine Fahne zu Ende, statt abzureissen. Ausgeklungen und
            // ohne Eingang rechnet keiner von beiden, auch der gewählte nicht.
            let ein = |typ: Effekttyp| {
                if self.fx_typ == typ {
                    (fx_l * send, fx_r * send)
                } else {
                    (0.0, 0.0)
                }
            };
            let (fuers_echo, fuer_den_hall) = (ein(Effekttyp::Echo), ein(Effekttyp::Hall));
            // Eine gestellte Zeit blendet das gewählte Echo auch in der Stille zu Ende.
            let blendet = self.fx_typ == Effekttyp::Echo && self.echo.blendet();
            let (echo_l, echo_r) = if fuers_echo == (0.0, 0.0) && self.echo.ruht() && !blendet {
                (0.0, 0.0)
            } else {
                self.echo.schritt(fuers_echo.0, fuers_echo.1)
            };
            let (hall_l, hall_r) = if fuer_den_hall == (0.0, 0.0) && self.hall.ruht() {
                (0.0, 0.0)
            } else {
                self.hall.schritt(fuer_den_hall.0, fuer_den_hall.1)
            };
            summe_l += echo_l + hall_l;
            summe_r += echo_r + hall_r;
            // Die Griffe des Pults: die ganze Summe samt Effekt-Slot, vor Booth, Summenregler und Limiter.
            (summe_l, summe_r) = self.griffe[GRIFF_PULT].schritt(summe_l, summe_r);
            #[cfg(test)]
            self.notiere(Abgriffstelle::VorMaster, 0, summe_l, summe_r);

            // Der Booth-Abgriff: hinter Master-Isolator, Master-Filter und Effekt-Slot —
            // und vor dem Summenregler.
            //
            // Genau darin liegt der Sinn des dritten Busses: Der Summenregler ist der Saal,
            // nicht die Kabine.
            let (booth_l, booth_r) = (summe_l, summe_r);

            let m = self.master.naechstes();
            let roh_l = summe_l * m;
            let roh_r = summe_r * m;
            #[cfg(test)]
            self.notiere(Abgriffstelle::NachSummenregler, 0, roh_l, roh_r);

            // Was der Kopfhörer vom Master hört: die Summe hinter Master-Isolator, Filter,
            // Effekt-Slot und Summenregler.
            //
            // Eigene Namen und nicht `roh_l` weiter unten: Der Limiter wird `roh_l`/`roh_r`
            // überschatten, und der Cue soll keine Decke mitbekommen.
            let (cue_master_l, cue_master_r) = (roh_l, roh_r);

            // Gemessen wird vor der Begrenzung.
            let live = self.master_kette.ausgang(roh_l, roh_r);

            // Die Dateivorschau. Die Livekette läuft immer weiter warm; zwischen ihr und der fertigen Datei
            // blendet ein Anteil, statt dass der Ausgang springt.
            let spielt = self.dateivorschau.as_ref().is_some_and(|p| p.spielt());
            self.vorschau_anteil
                .setze_ziel(if spielt { 1.0 } else { 0.0 });
            let anteil = self.vorschau_anteil.naechstes();
            if let Some(p) = self.dateivorschau.as_mut() {
                if spielt {
                    // Der Wechsel: Beim Ersetzen einer hörbaren Vorschau blendet er vom gehaltenen alten Frame auf den
                    // neuen Spieler, sonst steht er auf 1, und `kreuz` gibt den Frame Wort für Wort zurück.
                    self.vorschau_wechsel.setze_ziel(1.0);
                    let wechsel = self.vorschau_wechsel.naechstes();
                    let frame = p.naechstes();
                    // Was man aus dem Studio vorhört, klingt so leise wie das Studio und steht in seinem Pegel.
                    let frame = if p.aus_dem_studio() {
                        if let Some(spitze) = &mut self.studio_spitze {
                            *spitze = spitze.max(frame.0.abs()).max(frame.1.abs());
                        }
                        self.satt_vorschau
                            .schritt(frame.0 * beat_gain, frame.1 * beat_gain)
                    } else {
                        frame
                    };
                    self.vorschau_letzter = kreuz(self.vorschau_wechsel_start, frame, wechsel);
                } else if anteil <= 0.0 && p.ausgabe_aktiv() {
                    p.stop();
                }
            }
            let vorschau = self.vorschau_letzter;
            let hoerbar = anteil > 0.0;
            // Die letzte Klemme: dieselbe allerletzte Zeile wie am Live-Programm, `klemme` (±1, nicht endlich → 0).
            // Bewusst weder Limiter noch Soft-Clip: Die Datei hat ihr Ausgangsziel schon, eine weitere Färbung wäre eine
            // zweite Masterbearbeitung, und `Masterausgang` brächte 1,5 ms Vorlauf mit.
            let (links, rechts) = if hoerbar {
                kreuz(live, (klemme(vorschau.0), klemme(vorschau.1)), anteil)
            } else {
                live
            };
            if let Some(h) = &mut self.aufnahme_herkunft {
                let ursprung = if herkunft_neutral
                    && !h.fx_gesehen()
                    && m == 1.0
                    && echo_l == 0.0
                    && echo_r == 0.0
                    && hall_l == 0.0
                    && hall_r == 0.0
                {
                    self.schnitt.ausgabe_herkunft()
                } else {
                    super::herkunft::FrameHerkunft::Unbekannt
                };
                let metadaten = if matches!(
                    ursprung,
                    super::herkunft::FrameHerkunft::Schnitt { .. }
                        | super::herkunft::FrameHerkunft::Halt { .. }
                ) {
                    self.schnitt.ausgabe_metadaten()
                } else {
                    None
                };
                h.frame_mit_metadaten(
                    sample_offset,
                    ursprung,
                    self.master_kette.herkunft_weg(),
                    hoerbar,
                    metadaten,
                );
                if h.blenden_aktiv() {
                    let blende = if herkunft_neutral
                        && !h.fx_gesehen()
                        && m == 1.0
                        && echo_l == 0.0
                        && echo_r == 0.0
                        && hall_l == 0.0
                        && hall_r == 0.0
                    {
                        self.schnitt.ausgabe_blendenbeleg()
                    } else {
                        None
                    };
                    h.frame_mit_blenden(
                        sample_offset,
                        blende,
                        self.master_kette.herkunft_weg(),
                        hoerbar,
                    );
                }
            }
            // Die Summenmessung bleibt vor der Klemme: Eine übersteuerte Datei muss an der Clip-Anzeige sichtbar
            // bleiben. Bei Anteil 1 ist das die Datei selbst.
            if hoerbar {
                let (gemessen_l, gemessen_r) = kreuz((roh_l, roh_r), vorschau, anteil);
                master.nimm(gemessen_l, gemessen_r);
            } else {
                master.nimm(roh_l, roh_r);
            }
            self.stereo_messung.nimm(links, rechts);
            // Nur Tests: der letzte Abgriff eines Frames, er schliesst ihn ab.
            #[cfg(test)]
            self.notiere(Abgriffstelle::NachMaster, 0, links, rechts);

            // Der Cue-Bus, ganz zum Schluss. Er hängt vom begrenzten Master ab und muss
            // deshalb hinter ihm stehen.
            if cue_an {
                // 0 = nur Cue, 1 = nur Master. Linear geblendet: Cue und Master sind bei laufendem
                // Deck dasselbe Signal, also korreliert.
                let mix = self.cue_mix.naechstes();
                let kopfhoerer = self.cue_pegel.naechstes();
                // Der Master-Anteil kommt vor der Begrenzung (`cue_master_l`, nicht `links`).
                // Grund: ein Begrenzer je Ausgang, nie zwei hintereinander.
                let roh_live = (
                    (cue_l * (1.0 - mix) + cue_master_l * mix) * kopfhoerer,
                    (cue_r * (1.0 - mix) + cue_master_r * mix) * kopfhoerer,
                );
                // Die Dateivorschau ersetzt den Cue/Master-Mix und bekommt nur den Kopfhörerpegel; die Klemme
                // sitzt dahinter, denn der Pegel kann über 1 liegen.
                let roh_vorschau = (vorschau.0 * kopfhoerer, vorschau.1 * kopfhoerer);
                let (roh_cue_l, roh_cue_r) = if hoerbar {
                    kreuz(roh_live, roh_vorschau, anteil)
                } else {
                    roh_live
                };
                cue_summe.nimm(roh_cue_l, roh_cue_r);
                // Die Endstufe sieht auch während der Vorschau nur das Live-Programm: Die Livekette läuft warm weiter,
                // und nach dem Stop hält ihr Spitzenschutz nicht den Zustand der Datei. Der Ausgang ist die Kreuzblende
                // aus ihrem Ausgang und der geklemmten Vorschau.
                let live_cue = self.cue_ausgang.schritt(roh_live.0, roh_live.1);
                let cue_aus = if hoerbar {
                    kreuz(
                        live_cue,
                        (klemme(roh_vorschau.0), klemme(roh_vorschau.1)),
                        anteil,
                    )
                } else {
                    live_cue
                };
                // `get_mut` und kein Index: Ein zu kurzer Puffer darf den Callback nicht töten,
                // denn ein Panic dort ist Stille. Gerechnet und gemessen wird trotzdem weiter.
                if let Some(c) = cue_ziel.as_deref_mut()
                    && let Some(paar) = c.get_mut(cue_index..cue_index + 2)
                {
                    paar[0] = cue_aus.0;
                    paar[1] = cue_aus.1;
                }
                cue_index += 2;
            }

            // Der Booth-Bus. Er hängt vom Abgriff vor dem Summenregler ab und könnte
            // auch weiter oben stehen; er steht hier, damit die zwei Busse Zeile an Zeile
            // lesbar bleiben.
            if booth_an {
                let pegel = self.booth_gain.naechstes();
                // Wie beim Cue: Die Endstufe sieht nur das Live-Programm, die Vorschau bekommt den Booth-Pegel und danach
                // die Klemme.
                let live_booth = self.booth_ausgang.schritt(booth_l * pegel, booth_r * pegel);
                let booth_aus = if hoerbar {
                    kreuz(
                        live_booth,
                        (klemme(vorschau.0 * pegel), klemme(vorschau.1 * pegel)),
                        anteil,
                    )
                } else {
                    live_booth
                };
                // `get_mut` und kein Index, aus demselben Grund wie beim Cue
                // sechs Zeilen darüber: Ein Panic im Callback ist Stille.
                if let Some(b) = booth_ziel.as_deref_mut()
                    && let Some(paar) = b.get_mut(booth_index..booth_index + 2)
                {
                    paar[0] = booth_aus.0;
                    paar[1] = booth_aus.1;
                }
                booth_index += 2;
            }

            if kanaele == 2 {
                frame[0] = links;
                frame[1] = rechts;
            } else {
                let summe = (links + rechts) * 0.5;
                for kanal in frame.iter_mut() {
                    *kanal = summe;
                }
            }
            #[cfg(test)]
            super::blockprobe::abschnitt(super::blockprobe::A_MASTER, uhr);
        }
        // Ein angebrochener letzter Frame wäre sonst altes Rauschen im Puffer.
        bloecke.into_remainder().fill(0.0);
        // Ohne diese Zeile stünde bei abgeschaltetem Cue-Weg der Inhalt des letzten Blocks
        // im Ring — eine Schleife aus zwanzig Millisekunden.
        if let Some(c) = cue_ziel
            && let Some(rest) = c.get_mut(cue_index.min(c.len())..)
        {
            rest.fill(0.0);
        }
        // Und dasselbe für den Booth-Block, Wort für Wort aus demselben Grund.
        if let Some(b) = booth_ziel
            && let Some(rest) = b.get_mut(booth_index.min(b.len())..)
        {
            rest.fill(0.0);
        }

        self.messe(&vor_fader, &nach_fader, master, cue_summe, frames);
        self.ear_sources.finish(frames);
        if live.is_some() {
            self.live_beenden(0);
        }
        self.schnitt.melde();
        if let Some(p) = &self.dateivorschau {
            p.melde();
        }
        // Am Blockende, nie je Frame: Die Decks haben ihre Frames ohne Quelle lokal gezählt;
        // hier geht das Delta einmal an die geteilten Zähler.
        for deck in self.decks.iter_mut().take(self.aktive_kanaele) {
            deck.zaehler_veroeffentlichen();
        }
    }

    /// Die Live-Engine wird hier niemals angesprochen.
    pub(crate) fn rendere_pattern_roh(
        &mut self,
        aus: &mut [f32],
        payload: &crate::projekt::planung::CallbackPayload,
        routing: EreignisRouting,
        stimmenmix: &mut super::mustervorhoeren::StereoInstrumentMix,
    ) {
        let mut ereignis = 0usize;
        let mut spuren = [0.0f32; MAX_STIMMEN];
        let events = payload.events();
        // Mit den Bussen des Sequenzers dieselbe Blockpflege wie live (`rendere_mit_bussen_…`): Denormals, Umgehung
        // von Effektpaar, Raum und Delay.
        if stimmenmix.mit_seqbussen() {
            self.sequenzer.saeubere();
        }
        stimmenmix.beginne_block(&mut self.sequenzer, payload);
        for (offset, paar) in aus.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            stimmenmix.beginne_frame(&mut self.sequenzer);
            while let Some(event) = events
                .get(ereignis)
                .filter(|e| e.sample_offset as usize <= offset)
            {
                let ziel = routing.ziel_fuer(*event);
                stimmenmix.ereignis(*event, ziel);
                self.ereignis_frame = payload.device_start_frame().wrapping_add(offset as u64);
                self.wende_ereignis_an(u8::MAX, payload.generation(), *event, ziel);
                ereignis += 1;
            }
            stimmenmix.naechste_stimmen(&mut self.sequenzer, &mut spuren);
            let pegel = self.seq_gain.naechstes();
            let (links, rechts) = stimmenmix.naechstes(&mut self.sequenzer);
            let (links, rechts) = stimmenmix
                .bus_pegel(1.0)
                .unwrap_or((links * pegel, rechts * pegel));
            paar[0] = links;
            paar[1] = rechts;
        }
        // Einmal je Block (der Worker ruft in Blöcken zu höchstens 480 Frames): Denormals aus den Kanalzügen der
        // Vorhörung räumen, wie `saeubere` im Live-Callback.
        stimmenmix.saeubere();
    }

    /// Derselbe Lauf wie [`Self::rendere_pattern_roh`], mit vielen Abgriffen statt einer Summe:
    /// dieselben Ereignisse, dieselben Stimmen, je Frame schreibt der Stimmenmix jeden Abgriff
    /// (zwei Werte), und jeder trägt denselben Sequenzerpegel wie dort die Summe. Isolierter
    /// Offline-Worker; die Live-Engine wird hier nie angesprochen.
    pub(crate) fn rendere_pattern_abgriffe(
        &mut self,
        frames: usize,
        payload: &crate::projekt::planung::CallbackPayload,
        routing: EreignisRouting,
        stimmenmix: &mut super::mustervorhoeren::StereoInstrumentMix,
        abgriffe: &mut [Vec<f32>],
    ) {
        let mut ereignis = 0usize;
        let mut spuren = [0.0f32; MAX_STIMMEN];
        let events = payload.events();
        // Dieselbe Blockpflege wie im Beat, sobald die Busse mitrechnen (`rendere_pattern_roh`).
        if stimmenmix.mit_seqbussen() {
            self.sequenzer.saeubere();
        }
        stimmenmix.beginne_block(&mut self.sequenzer, payload);
        for offset in 0..frames {
            stimmenmix.beginne_frame(&mut self.sequenzer);
            while let Some(event) = events
                .get(ereignis)
                .filter(|e| e.sample_offset as usize <= offset)
            {
                let ziel = routing.ziel_fuer(*event);
                stimmenmix.ereignis(*event, ziel);
                self.ereignis_frame = payload.device_start_frame().wrapping_add(offset as u64);
                self.wende_ereignis_an(u8::MAX, payload.generation(), *event, ziel);
                ereignis += 1;
            }
            stimmenmix.naechste_stimmen(&mut self.sequenzer, &mut spuren);
            let pegel = self.seq_gain.naechstes();
            stimmenmix.naechste_abgriffe(&mut self.sequenzer, pegel, abgriffe);
        }
        stimmenmix.saeubere();
    }

    /// Nur beim Aufbau, vor dem ersten Callback. Kein Ring-/Boxwechsel im Lauf.
    pub(crate) fn mit_aufnahme_herkunft(&mut self, herkunft: super::herkunft::HerkunftAudio) {
        self.schnitt.aktiviere_herkunft();
        if herkunft.blenden_aktiv() {
            self.schnitt.aktiviere_blendenbeleg();
        }
        self.aufnahme_herkunft = Some(Box::new(herkunft));
    }

    fn herkunft_nur_schnitt(&self, stehend: u16) -> bool {
        self.testton.ruht() && self.sequenzer.ruht()
            // Nur tatsächlich übersprungene Kanäle tragen sicher nichts bei.
            // Eine später im Block erreichte IIR-Ruhegrenze reicht dafür nicht.
            && (0..self.aktive_kanaele).all(|i| (stehend >> (i & 15)) & 1 != 0)
            && self.sequenzer_deck.iter().all(Option::is_none)
            && self.decks.iter().take(self.aktive_kanaele)
                .all(|d| !d.hat_track() && !d.laeuft())
            && !self.mithoerer.haengt()
            && self.griffe.iter().all(super::dsp::Griffe::ruht)
            && self.echo.ruht() && self.hall.ruht()
            && self.master_kette.herkunft_vor_effekt_neutral()
    }

    /// Nummer eines tatsächlich ausgeführten Schnittbefehls, veröffentlicht am Blockende.
    pub(crate) fn markiere_schnitt_befehl(&mut self, nummer: u64) {
        self.schnitt.markiere_befehl(nummer);
    }

    pub(crate) fn pattern_ruht(&self) -> bool {
        self.sequenzer.ruht()
    }

    pub(crate) fn setze_pattern_quellvertrag(&mut self, spur: Stimme, grundnote: u8, limit: u16) {
        self.sequenzer
            .setze_instanzquellvertrag(spur, grundnote, limit);
    }

    pub(crate) fn setze_pattern_busse_extern(&mut self) {
        self.sequenzer.setze_busse_extern();
    }

    /// Offline: Der Stemexport „Wie im Mixer“ braucht die Rückwege auch einzeln. Vor dem ersten Frame.
    pub(crate) fn trenne_pattern_rueckwege(&mut self) {
        self.sequenzer.trenne_rueckwege();
    }

    /// Nur Tests: derselbe Plan durch den Sequenzer, wie ihn der Callback spielt — die Mischschleife mit
    /// Kanalzug, Fader, Pan und Bussen des Sequenzers, vor dem Hörpegel und ohne Mastereinheit. Die Gegenseite des
    /// Offline-Zwillings im Test „live gleich Render“ (`server/seq_klangladen.rs`). Je Block wie live einmal
    /// `saeubere`.
    #[cfg(test)]
    pub(crate) fn rendere_pattern_live(
        &mut self,
        aus: &mut [f32],
        payload: &crate::projekt::planung::CallbackPayload,
        routing: EreignisRouting,
    ) {
        self.sequenzer.saeubere();
        // Wie der Callback (`fuer_jede_lage`): erst wenn die Zeitlinie klingt, je Block mit dem Anker ihres Pakets.
        if let Some(lage) = payload.lage() {
            let ab = payload.device_start_frame();
            self.sequenzer
                .lage_der_zeitlinie(payload.generation(), ab, Some((lage, ab)));
        }
        let mut ereignis = 0usize;
        let events = payload.events();
        for (offset, paar) in aus.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            while let Some(event) = events
                .get(ereignis)
                .filter(|e| e.sample_offset as usize <= offset)
            {
                let ziel = routing.ziel_fuer(*event);
                self.ereignis_frame = payload.device_start_frame().wrapping_add(offset as u64);
                self.wende_ereignis_an(u8::MAX, payload.generation(), *event, ziel);
                ereignis += 1;
            }
            let (links, rechts) = self.sequenzer.naechstes_stereo();
            paar[0] = links;
            paar[1] = rechts;
        }
    }

    /// Die Pegel der Mixerseite, einmal je Block hinter dem Rendern: Wo jemand sie abfragt, werden die gehaltenen
    /// Spitzen abgelesen und fallen um `rest` zurück; überall sonst kostet es einen Vergleich je Sequenzer.
    pub(super) fn melde_seq_pegel(
        &mut self,
        ziele: &[super::telemetrie::SeqPegelTelemetrie; crate::commands::SEQ_ADRESSEN],
        rest: f32,
    ) {
        let alle = std::iter::once(Some(&mut self.sequenzer))
            .chain(self.sequenzer_deck.iter_mut().map(Option::as_deref_mut));
        let mut studio_an = None;
        for (sequenzer, ziel) in alle.zip(ziele) {
            let an = ziel.gewuenscht();
            studio_an = studio_an.or(Some(an));
            let Some(sequenzer) = sequenzer else {
                continue;
            };
            // Jeden Block geholt, auch ohne Frage: Ein alter Verlust soll später nicht als neuer erscheinen.
            let gekuerzt = sequenzer.live_gekuerzt();
            if an {
                sequenzer.mixmessung_ablesen(rest, |platz, wert| ziel.melde(platz, wert));
                ziel.melde_gekuerzt(gekuerzt);
            }
            sequenzer.mixmessung_an(an);
        }
        // Die Summe des globalen steht hinter seinen Griffen: In der Stille vor einem Drop fällt auch der Pegel.
        self.studio_spitze = (studio_an == Some(true)).then(|| {
            let Some(spitze) = self.studio_spitze else {
                return 0.0;
            };
            if let Some(ziel) = ziele.first() {
                ziel.melde(super::Messplatz::SUMME, spitze);
            }
            if spitze < 1.0e-6 { 0.0 } else { spitze * rest }
        });
    }

    #[inline]
    fn sequenzer_an_adresse(&mut self, adresse: u8) -> Option<&mut Sequenzer> {
        match adresse {
            u8::MAX => Some(&mut self.sequenzer),
            0..=15 => self.sequenzer_deck[usize::from(adresse)].as_deref_mut(),
            _ => None,
        }
    }

    /// Nur Tests: die klingenden Stimmeneinheiten des globalen Sequenzers.
    #[cfg(test)]
    pub(crate) fn live_stimmen_fuer_test(&self) -> usize {
        self.sequenzer.live_zahl()
    }

    #[inline]
    fn halte_legacy_zeitlinie(&mut self, adresse: u8) {
        if let Some(sequenzer) = self.sequenzer_an_adresse(adresse) {
            sequenzer.halte_legacy_raster_an();
        }
    }

    /// Setzt einen Kanalfader oder -send aus einer Automationsspur.
    ///
    /// Derselbe Glätter, den `AudioBefehl::DeckGainDb` und
    /// `AudioBefehl::DeckSendGain` stellen — kein zweiter Zustand, kein
    /// zweiter Weg. Und derselbe Durchschlag: Ein nicht endlicher Wert
    /// lässt den Kanal stehen, statt ihn stillzulegen.
    #[inline]
    fn setze_kanal_aus_automation(&mut self, kanal: u8, wert: f32, fader: bool) {
        let index = usize::from(kanal);
        if index >= MAX_KANAELE || !wert.is_finite() {
            return;
        }
        let faktor = wert.clamp(0.0, 1.0);
        if fader {
            self.fader[index].setze_ziel(faktor);
        } else {
            self.deck_send[index].setze_ziel(faktor);
        }
    }

    #[inline]
    fn wende_ereignis_an(
        &mut self,
        adresse: u8,
        generation: u32,
        event: CallbackEvent,
        ziel: EreignisZiel,
    ) {
        // Der Kanalzug zuerst. Ein Deck ohne eigenen Sequenzer hat keine
        // Zeitlinienadresse im Feld darunter; die Suche gäbe `None` und träfe die Fahrt
        // auf seinen Fader nie.
        if let (
            CallbackEventKind::Automation,
            CallbackData::Automation { value, .. },
            Some(
                kanalziel
                @ (AutomationsZiel::KanalFader { .. } | AutomationsZiel::KanalSend { .. }),
            ),
        ) = (event.kind, event.data, ziel.automation)
        {
            match kanalziel {
                AutomationsZiel::KanalFader { deck } => {
                    self.setze_kanal_aus_automation(deck, value, true);
                }
                AutomationsZiel::KanalSend { deck } => {
                    self.setze_kanal_aus_automation(deck, value, false);
                }
                // Die beiden Stimmenziele sind oben schon ausgeschlossen;
                // erschöpfend bleibt der Arm trotzdem, damit ein drittes
                // Kanalziel hier auffällt statt still durchzufallen.
                AutomationsZiel::StimmeGain
                | AutomationsZiel::StimmeFilter { .. }
                | AutomationsZiel::GeraetParam { .. }
                | AutomationsZiel::EffektParam { .. }
                | AutomationsZiel::Clubfilter { .. } => {}
            }
            return;
        }
        // Audioclips an die gebundene Bank. Start, Stopp und Reset ändern Zahlen in einem festen Pool; ohne
        // Bank oder mit fremder Epoche bleibt es still.
        if let Some(clips) = self.clips_an(adresse)
            && clips.adresse() == Some(adresse)
        {
            match (event.kind, event.data) {
                (
                    CallbackEventKind::ClipStart,
                    CallbackData::Clip {
                        kind: CallbackClipKind::Audio,
                        resource,
                        source_frame,
                        gain,
                    },
                ) => {
                    clips.starte(event.identity, resource, source_frame, gain, ziel.auftrag);
                }
                (CallbackEventKind::ClipStop, _) => clips.beende(event.identity),
                (CallbackEventKind::TransportReset, _) => clips.reset(),
                _ => {}
            }
        }
        // Steht das Studio, landet auch kein Drop mehr: Sein Einschlag fiele in die Stille.
        if adresse == u8::MAX
            && let CallbackData::Reset {
                reason: crate::projekt::planung::ResetReason::Stop,
            } = event.data
        {
            self.griffe[GRIFF_STUDIO].loese(super::dsp::Griff::Drop);
        }
        let ereignis_frame = self.ereignis_frame;
        let Some(sequenzer) = self.sequenzer_an_adresse(adresse) else {
            return;
        };
        let id = NotenInstanzId {
            generation,
            container: event.identity.container.0,
            event: event.identity.event.0,
            occurrence: event.identity.occurrence,
            loop_iteration: event.identity.loop_iteration,
            sub_index: event.identity.sub_index,
            reserved: event.identity.reserved,
        };
        // Woher das Ereignis stammt: Musterplatz, Plan und Fenster. Ein neuer Plan beendet die Ruhe des alten — ein
        // Vergleich je Ereignis, ohne Ruhe sonst nichts.
        let herkunft = Herkunft {
            muster: event.muster,
            auftrag: ziel.auftrag,
            lage: Herkunft::lage(event.identity.occurrence, event.identity.loop_iteration),
        };
        sequenzer.sieh_auftrag(ziel.auftrag);
        match (event.kind, event.data) {
            (
                CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn,
                CallbackData::Note {
                    pitch,
                    velocity,
                    mode,
                    vor,
                    silbe,
                    laenge,
                    ..
                },
            ) => {
                let Some(spur) = ziel.stimme else {
                    return;
                };
                let dauer = match mode {
                    CallbackNoteMode::Gate => NotenDauer::Gate,
                    CallbackNoteMode::OneShot => NotenDauer::OneShot,
                    CallbackNoteMode::Liegend | CallbackNoteMode::Naht => {
                        let dauer = if event.kind == CallbackEventKind::TriggerOn {
                            NotenDauer::OneShot
                        } else {
                            NotenDauer::Gate
                        };
                        // Mitten in einer Aufnahme eingestiegen: Sie setzt dort in ihrer Datei ein.
                        if sequenzer.liegt_in_aufnahme(spur, pitch, vor) {
                            sequenzer.setze_ereignisframe(ereignis_frame);
                            let _ =
                                sequenzer.starte_in_aufnahme(spur, id, pitch, velocity, dauer, vor);
                            return;
                        }
                        // Die Ereignisse kommen in der Reihenfolge ihrer Anfänge.
                        if dauer == NotenDauer::OneShot {
                            if mode == CallbackNoteMode::Liegend {
                                sequenzer.schneide_gruppe(spur);
                            }
                            return;
                        }
                        // Mitten im Ton: Nur was einen Ton hält, setzt hier ein.
                        if !sequenzer.haelt_ton(spur) {
                            return;
                        }
                        dauer
                    }
                };
                sequenzer.setze_ereignisframe(ereignis_frame);
                sequenzer.setze_silbe(silbe, if vor == 0 { laenge } else { 0 });
                let _ = sequenzer.starte_instanz(spur, id, pitch, velocity, dauer);
            }
            (CallbackEventKind::NoteOff | CallbackEventKind::TriggerOff, _) => {
                let _ = sequenzer.beende_instanz(id);
            }
            (CallbackEventKind::TransportReset, CallbackData::Reset { reason }) => {
                use crate::projekt::planung::ResetReason;
                match reason {
                    // Kein Abbruch: Was klingt, klingt in den nächsten Umlauf hinein, wie im Export.
                    ResetReason::Loop => sequenzer.schleife_von_vorn(),
                    ResetReason::Kreis { frames } => sequenzer.naht_im_kreis(frames),
                    ResetReason::Seek => {
                        let _ = sequenzer.reset_instanzstimmen();
                    }
                    // Ein Stopp oder ein ersetzter Plan (nicht nahtlos) löst jeden Griff; ein Sprung und der
                    // Schleifenpunkt nicht — die Hand zieht dort weiter.
                    ResetReason::Stop => {
                        sequenzer.loese_alle_griffe();
                        sequenzer.lauf_endet();
                        let _ = sequenzer.reset_instanzstimmen();
                    }
                }
            }
            (CallbackEventKind::Automation, CallbackData::Automation { value, .. }) => {
                if let Some(spur) = ziel.stimme {
                    match ziel.automation {
                        // Eine Pegelbahn, die die Hand beim Loslassen ausgeschaltet hat, setzt im laufenden Plan
                        // keinen Pegel mehr — nur diese Bahn, nur bis zu ihrem Fensterende.
                        Some(AutomationsZiel::StimmeGain) => {
                            sequenzer.setze_stimme_gain_aus_bahn(spur, value, herkunft);
                        }
                        Some(AutomationsZiel::StimmeFilter { guete }) => {
                            sequenzer.setze_stimme_filter(spur, value, guete);
                        }
                        // Kanalziele sind oben abgehandelt und kommen hier
                        // nie an; der Arm steht, damit `match` erschoepfend
                        // bleibt und ein neues Ziel auffaellt.
                        Some(
                            AutomationsZiel::KanalFader { .. } | AutomationsZiel::KanalSend { .. },
                        ) => {}
                        // Ein Geräteregler bewegt sich nur über Fahrten; ein blosser Punktwert darauf
                        // bleibt wirkungslos.
                        Some(
                            AutomationsZiel::GeraetParam { .. }
                            | AutomationsZiel::EffektParam { .. }
                            | AutomationsZiel::Clubfilter { .. },
                        ) => {}
                        // Unbekannte Parameter duerfen nie auf gut Glueck
                        // einen anderen Regler bewegen.
                        None => {}
                    }
                }
            }
            // Eine Strecke oder Freigabe auf einen Geräteregler: an die Fahrtenbank des
            // Sequenzers. Ohne gebundene Stimme oder ohne Geräteziel geschieht nichts.
            (
                CallbackEventKind::Automation,
                CallbackData::Fahrt {
                    kurve,
                    frames,
                    von,
                    bis,
                    t0,
                    t1,
                    ..
                },
            ) => {
                if let (Some(spur), Some(AutomationsZiel::GeraetParam { index, log, stufen })) =
                    (ziel.stimme, ziel.automation)
                {
                    if kurve == crate::projekt::planung::FAHRT_FREI {
                        sequenzer.gib_fahrt_frei_von(spur, index, herkunft);
                    } else {
                        sequenzer.starte_fahrt_von(
                            spur, index, log, stufen, kurve, frames, von, bis, t0, t1, herkunft,
                        );
                    }
                }
                // Das Fenster einer Pegelbahn endet: Der Pegel der Spur gilt wieder.
                if let (Some(spur), Some(AutomationsZiel::StimmeGain)) =
                    (ziel.stimme, ziel.automation)
                    && kurve == crate::projekt::planung::FAHRT_FREI
                {
                    sequenzer.gib_pegel_frei(spur, herkunft);
                }
                // Der Clubfilter gehört keiner Spur.
                if let Some(AutomationsZiel::Clubfilter { platz }) = ziel.automation {
                    if kurve == crate::projekt::planung::FAHRT_FREI {
                        sequenzer.gib_clubfahrt_frei(platz, herkunft);
                    } else {
                        sequenzer.starte_clubfahrt(
                            platz,
                            super::sequenzer::FxStrecke {
                                log: false,
                                kurve,
                                frames,
                                von,
                                bis,
                                t0,
                                t1,
                            },
                            herkunft,
                        );
                    }
                }
                // Dieselbe Strecke auf einen Effekt der Spur.
                if let (
                    Some(spur),
                    Some(AutomationsZiel::EffektParam {
                        effekt,
                        kennung,
                        log,
                        faktor,
                    }),
                ) = (ziel.stimme, ziel.automation)
                {
                    if kurve == crate::projekt::planung::FAHRT_FREI {
                        sequenzer.gib_fx_fahrt_frei(spur, effekt, kennung);
                    } else {
                        sequenzer.starte_fx_fahrt(
                            spur,
                            effekt,
                            kennung,
                            super::sequenzer::FxStrecke {
                                log,
                                kurve,
                                frames,
                                von: von * faktor,
                                bis: bis * faktor,
                                t0,
                                t1,
                            },
                        );
                    }
                }
            }
            // Patternclips tragen ihre Noten als eigene Ereignisse. ClipStop versucht
            // trotzdem, eine gleichidentische Instanz sauber zu beenden.
            (CallbackEventKind::ClipStop, _) => {
                let _ = sequenzer.beende_instanz(id);
            }
            // Tempo je Muster: Ab hier läuft der Takt so schnell wie das Fenster, das beginnt.
            (CallbackEventKind::PatternSwitch, CallbackData::Tempo { bpm }) => {
                sequenzer.wende_tempo(bpm, ereignis_frame);
            }
            // Klang je Muster: der Klangsatz des Musterplatzes aus der Tafel des Sequenzers. Ohne Tafel oder ohne
            // den Platz geschieht nichts.
            (CallbackEventKind::PatternSwitch, CallbackData::Klang { platz }) => {
                // Der Klang eines Fensters nennt auch, welches Muster klingt — er kommt an jeder Kante vor den Fahrten
                // und wird nach einem Sprung aufgeholt. Platz ab 0, der Musterplatz zählt ab 1.
                sequenzer.muster_fenster(u16::from(platz) + 1, herkunft.lage);
                sequenzer.wende_klang_platz(platz);
            }
            // Ein Fenster beginnt: Der Sequenzer weiß, welches Muster klingt, und die Ruhe einer ausgeschalteten Bahn
            // endet am Fensterende ihres Musters.
            (CallbackEventKind::PatternSwitch, CallbackData::Pattern { .. }) => {
                sequenzer.muster_fenster(event.muster, herkunft.lage);
            }
            (
                CallbackEventKind::ClipStart | CallbackEventKind::PatternSwitch,
                CallbackData::Clip { .. } | CallbackData::Pattern { .. },
            ) => {}
            _ => {}
        }
    }

    /// Zustand des Sequenzers für die Telemetrie. Welche Stimme in welchem Muster-Platz
    /// vorkommt, als 32 Bit. Welche Sequenzer-Stimmen einen Audio-Clip tragen.
    pub fn sequenzer_clip_maske(&self) -> u64 {
        self.sequenzer.clip_maske()
    }

    /// Der tatsaechlich im Callback vorhandene Sequenzer eines Decks.
    pub fn deck_sequenzer(&self, deck: DeckId) -> Option<&Sequenzer> {
        self.sequenzer_deck[deck.index()].as_deref()
    }

    /// Nur der reine Trackinhalt liefert eine nominale Track-Endwarnung.
    /// Ein noch auslaufender Quellenwechsel und das globale Sequenzerziel
    /// gehören ebenfalls nicht zu einer vollständig geführten Trackquelle.
    pub(super) fn deck_track_fuehrt(&self, deck: DeckId) -> bool {
        let i = deck.index();
        i < self.aktive_kanaele
            && self.sequenzer_deck[i].is_none()
            && self.seq_deck_anteil[i].ruht()
            && self.seq_deck_anteil[i].wert() == 0.0
            && !self.seq_ziel_kanal.is_some_and(|z| usize::from(z) == i)
            && !self.seq_ziel.is_some_and(|z| usize::from(z) == i)
    }

    pub fn sequenzer_belegung(&self) -> u32 {
        self.sequenzer.belegung()
    }

    /// Dieselbe Auskunft fuer alle acht Stimmen, ein Wort je Platz.
    pub fn sequenzer_belegung_plaetze(&self) -> [u64; crate::audio::SLOTS] {
        self.sequenzer.belegung_plaetze()
    }

    pub fn sequenzer_stimmen(&self) -> usize {
        self.sequenzer.aktive_stimmen()
    }

    /// Die gehaltenen Griffe je Ort als Maske, einmal je Block für die Telemetrie.
    pub fn griffmasken(&self) -> [u16; 2] {
        [
            self.griffe[GRIFF_STUDIO].maske(),
            self.griffe[GRIFF_PULT].maske(),
        ]
    }

    /// Wo der Drop je Ort steht, einmal je Block für die Telemetrie.
    pub fn dropstaende(&self) -> [Option<super::dsp::DropStand>; 2] {
        [
            self.griffe[GRIFF_STUDIO].dropstand(),
            self.griffe[GRIFF_PULT].dropstand(),
        ]
    }

    pub fn sequenzer_zustand(&self) -> (bool, usize, f64, u8) {
        (
            self.sequenzer.laeuft(),
            self.sequenzer.aktueller_schritt(),
            self.sequenzer.bpm(),
            self.sequenzer.bass_note(),
        )
    }

    /// Der Frame-Zähler des Sequenzers.
    ///
    /// Eine eigene Funktion und nicht ein fünfter Platz im Tupel von
    /// [`Self::sequenzer_zustand`]: Das Tupel wird an einer Stelle
    /// auseinandergenommen, und ein fünftes namenloses Feld dort liest
    /// niemand mehr richtig.
    pub fn sequenzer_sample(&self) -> u64 {
        self.sequenzer.sample()
    }

    /// Um so viele Frames klingt der globale Sequenzer hinter seiner Zeitlinie.
    pub fn sequenzer_verzug(&self) -> u32 {
        self.sequenzer.verzug_frames()
    }

    /// Platz und Kettenstand: bearbeitet, klingend, Glied, Wiederholung,
    /// Kettenlänge.
    ///
    /// Eine eigene Funktion neben [`Self::sequenzer_zustand`], damit die
    /// bestehende Signatur nicht auf sieben Werte anwächst — ein Tupel, das
    /// niemand mehr auseinanderhält, ist der Anfang von Verwechslungen.
    pub fn kettenzustand(&self) -> (usize, usize, usize, u8, usize) {
        let (glied, durchlauf) = self.sequenzer.kettenstand();
        (
            self.sequenzer.bearbeiteter_platz(),
            self.sequenzer.klingender_platz(),
            glied,
            durchlauf,
            self.sequenzer.ketten_laenge(),
        )
    }

    /// Welche aktiven Kanäle stehen — Bit `i` gesetzt heisst: Kanal `i` gibt in diesem Block Stille und ändert nichts an
    /// seinem Zustand; die Schleife in [`Mixer::rendere_mit_bussen_ereignissen`] darf ihn überspringen. Einmal je Block
    /// gefragt, nie je Frame: sechzehn Kanäle mal rund zwanzig Vergleiche.
    ///
    /// `min(16)`: Die Maske hat sechzehn Bits; die Kanalzahl ist ohnehin auf [`MAX_KANAELE`] geklemmt, die Grenze macht die
    /// Verschiebung panikfrei, ohne sich darauf zu verlassen.
    #[inline]
    fn stehende_kanaele(&self) -> u16 {
        #[cfg(test)]
        if self.ueberspringen_aus {
            return 0;
        }
        let mut maske = 0u16;
        for i in 0..self.aktive_kanaele.min(16) {
            if self.kanal_steht(i) {
                maske |= 1u16 << i;
            }
        }
        maske
    }

    /// Ob Kanal `i` steht: Er gibt Stille und jede Rechnung seines Kanalzugs wäre ein Fixpunkt.
    ///
    /// Was ein stehender Kanal weiter tun müsste, ist die Frage dieser Funktion; die Antwort ist: nichts — solange alles ruht,
    /// was noch etwas tun könnte. Die Fragen von [`Mixer::alles_ruht`], soweit sie diesen Kanal betreffen — nicht wörtlich
    /// dieselben.
    #[inline]
    fn kanal_steht(&self, i: usize) -> bool {
        !self.transfer_taps.active(i)
            && (self.ohne_bedingung(1) || self.decks[i].steht())
            // Ein klingender Clip der Deckzeitlinie hält den Kanal wach — auch ohne eigenes Ereignis im Block.
            && self.deck_clips.get(i).is_none_or(super::zeitlinienclips::ZeitlinienClips::ruht)
            && self.sequenzer_deck[i].is_none()
            && self.seq_deck_anteil[i].ruht()
            && !self.seq_ziel_kanal.is_some_and(|z| usize::from(z) == i)
            // Und der Sollwert: Der Befehl setzt `seq_ziel`, `seq_ziel_kanal` zieht erst der Frame-Loop nach — nach dieser Maske.
            // Wer ihn nicht fragt, überspringt den Zielkanal in genau dem Block, in dem er den Beat bekommt.
            && (self.ohne_bedingung(8) || !self.seq_ziel.is_some_and(|z| usize::from(z) == i))
            && (self.ohne_bedingung(2) || self.kanalfx[i].ruht())
            && self.effektfolgen[i].ruht()
            && (self.ohne_bedingung(4) || self.rampen_des_kanals_ruhen(i))
            && self.eq[i].iter().all(|kern| kern.ruht())
            && self.filter[i].ruht()
    }

    /// Die abgelöste Clipbank der Zeitlinie, sobald keine Stimme mehr aus ihr liest. Nur bei freiem
    /// Entsorgungsplatz aufrufen; ohne vorige Bank kostet die Frage einen Vergleich.
    pub(crate) fn zeitlinien_clips_abfall(&mut self) -> Option<Abfall> {
        // Höchstens ein Kasten je Aufruf (ein Müllplatz); die übrigen kommen im nächsten Block. Siebzehn Vergleiche.
        if let Some(alt) = self.zeitlinien_clips.abfall() {
            return Some(Abfall::ZeitlinienClips(alt));
        }
        self.deck_clips
            .iter_mut()
            .find_map(super::zeitlinienclips::ZeitlinienClips::abfall)
            .map(Abfall::ZeitlinienClips)
    }

    /// Der Clipspieler einer Zeitlinienadresse: 255 der globale, 0 bis 15 der des Decks. Sonst `None`. Callback:
    /// ein Vergleich und ein `get_mut` — kein Index, der panicken könnte.
    #[inline]
    fn clips_an(&mut self, adresse: u8) -> Option<&mut super::zeitlinienclips::ZeitlinienClips> {
        if adresse == u8::MAX {
            Some(&mut self.zeitlinien_clips)
        } else {
            self.deck_clips.get_mut(usize::from(adresse))
        }
    }

    /// Höchstens ein fertiger Kasten pro Block, nur bei freiem Entsorgungsplatz aufrufen.
    pub(crate) fn effektfolgen_abfall(&mut self) -> Option<Abfall> {
        if !self.effektfolgen_offen {
            return None;
        }
        #[cfg(test)]
        {
            self.effektfolgen_suchen += 1;
        }
        for folge in &mut self.effektfolgen {
            if let Some(alt) = folge.abfall() {
                return Some(Abfall::Effektfolge(alt));
            }
        }
        if let Some(alt) = self.sequenzer.effektfolgen_abfall() {
            return Some(Abfall::Effektfolge(alt));
        }
        for seq in self.sequenzer_deck.iter_mut().flatten() {
            if let Some(alt) = seq.effektfolgen_abfall() {
                return Some(Abfall::Effektfolge(alt));
            }
        }
        // Nichts abzuholen.
        let wartet = self
            .effektfolgen
            .iter()
            .any(super::effektfolge::KanalFolge::wartet)
            || self.sequenzer.effektfolgen_warten()
            || self
                .sequenzer_deck
                .iter()
                .flatten()
                .any(|s| s.effektfolgen_warten());
        self.effektfolgen_offen = wartet;
        None
    }

    /// Ob der Test eine Bedingung des Überspringens weglässt (Bit 1: das Deck, 2: der Insert-Slot, 4: die Rampen, 8: der
    /// Sollwert des Sequenzerziels). Im Betrieb nie: Dort ist es die Konstante `false`.
    #[inline(always)]
    fn ohne_bedingung(&self, bit: u8) -> bool {
        #[cfg(test)]
        {
            self.ueberspringen_ohne & bit != 0
        }
        #[cfg(not(test))]
        {
            let _ = bit;
            false
        }
    }

    /// Ob alle Rampen des Kanals `i` am Ziel stehen (siehe [`Mixer::kanal_steht`]).
    #[inline]
    fn rampen_des_kanals_ruhen(&self, i: usize) -> bool {
        let baender = &self.eq_gain[i];
        let neutral = baender[Band::Tief.index()].wert() == 1.0
            && baender[Band::Mitte.index()].wert() == 1.0
            && baender[Band::Hoch.index()].wert() == 1.0;
        self.trim[i].ruht()
            && self.fader[i].ruht()
            && self.xfade[i].ruht()
            && self.deck_send[i].ruht()
            && baender.iter().all(Glaetter::ruht)
            && self.eq_blende[i].ruht()
            // Das Ziel der Blende setzt der Frame-Loop je Frame aus den Bandfaktoren; steht sie woanders, hat er noch etwas
            // zu tun.
            && self.eq_blende[i].wert() == if neutral { 0.0 } else { 1.0 }
    }

    /// Ob alle Quellen still sind und ausgeklungen.
    ///
    /// Ruhe heisst hier: nichts klingt und nichts ist unterwegs. Wer nur das Erste
    /// zählt, baut sich einen Sprung ein: `rendere` steigt bei `true` aus, bevor ein
    /// einziges `naechstes()` gelaufen ist.
    fn alles_ruht(&self) -> bool {
        // Die Filter müssen mitgezählt werden: Ein Deck kann längst stehen,
        // während EQ und Sweep noch ausklingen. Kürzt man da schon ab, wird
        // der Ausklang mitten im Signal abgeschnitten — hörbar als Knacks.
        self.dateivorschau.as_ref().is_none_or(|p| !p.ausgabe_aktiv())
            && self.vorschau_anteil.wert() == 0.0
            && self.testton.ruht()
            && self.sequenzer.ruht()
            && self.griffe.iter().all(super::dsp::Griffe::ruht)
            && self.sequenzer_deck.iter().take(self.aktive_kanaele).flatten().all(|s| s.ruht())
            && self.seq_deck_anteil.iter().take(self.aktive_kanaele).all(Glaetter::ruht)
            && self.sequenzer_deck.iter().zip(&self.seq_deck_wechsel).take(self.aktive_kanaele)
                .all(|(seq, wechsel)| seq.is_none() || wechsel.ruht())
            // Und die Stimmen-Effektfolgen der Deck-Sequenzer hinter der Kanalzahl: Sie klingen mit Stille aus.
            && self.sequenzer_deck.iter().skip(self.aktive_kanaele).flatten()
                .all(|s| s.effektfolgen_ruhen())
            && self.schnitt.ruht()
            // Ein klingender Zeitlinienclip hält wach — auch in einem Block ohne eigenes Ereignis.
            && self.zeitlinien_clips.ruht()
            && self.deck_clips.iter().all(super::zeitlinienclips::ZeitlinienClips::ruht)
            // Und die Insert-Slots der aktiven Kanaele.
            //
            // `take(aktive_kanaele)` und nicht alle sechzehn: Ein Kanal jenseits der Grenze
            // wird nicht gerechnet, sein Slot kann also nie wieder ruhen
            // (`verkleinern_findet_zurueck_in_die_ruhe`).
            && self.kanalfx.iter().take(self.aktive_kanaele).all(KanalFx::ruht)
            && self.effektfolgen.iter().all(super::effektfolge::KanalFolge::ruht)
            // Ein haengender Monitor-Ring haelt wach. Sonst kuerzte `rendere` bei sonstiger
            // Stille ab, und das Mithoeren verstummte genau dann, wenn es gebraucht wird: wenn
            // sonst nichts laeuft und jemand ins Mikrofon spricht.
            && !self.mithoerer.haengt()
            // Ein Kanal, den der Sequenzer führt, gilt nicht als ruhend, nur weil sein Deck
            // keinen Track hat. Sonst kürzte `rendere` bei sonstiger Stille ab, und der
            // zugewiesene Beat verstummte.
            && self
                .decks
                .iter()
                .take(self.aktive_kanaele)
                .enumerate()
                .all(|(i, d)| {
                    !d.laeuft()
                        && !d.hat_track()
                        && !self.seq_ziel_kanal.is_some_and(|z| usize::from(z) == i)
                })
            // Und ein Wechsel, der noch aussteht, hält ebenfalls wach.
            //
            // Ohne diese Zeile klemmte der Zustand.
            && self.transfer_taps.idle()
            && self.seq_ziel == self.seq_ziel_kanal
            && self
                .eq
                .iter()
                .take(self.aktive_kanaele)
                .all(|kanaele| kanaele.iter().all(|i| i.ruht()))
            && self
                .filter
                .iter()
                .take(self.aktive_kanaele)
                .all(|f| f.ruht())
            // Und jede laufende Rampe — aus dem Grund im Kopfkommentar.
            && self.master.ruht()
            && self.seq_gain.ruht()
            && self.satt.ruht()
            // Und die Blende der Sequenzer-Quelle — aus demselben Grund wie jede Rampe hier.
            && self.seq_anteil.ruht()
            && self.fx_send.ruht()
            && self
                .xfade
                .iter()
                .take(self.aktive_kanaele)
                .all(Glaetter::ruht)
            // Auch der Trim.
            && self
                .trim
                .iter()
                .take(self.aktive_kanaele)
                .all(Glaetter::ruht)
            // Und der Kanalfader, aus genau demselben Grund.
            && self
                .fader
                .iter()
                .take(self.aktive_kanaele)
                .all(Glaetter::ruht)
            // Und der Effekt-Send je Kanal, aus demselben Grund und mit derselben Reichweite:
            // Der Frame-Loop zieht seinen Schritt nur in `0..aktive_kanaele`. Über
            // `MAX_KANAELE` gefragt bliebe eine Rampe eines abgeschalteten Kanals für immer
            // laufend.
            && self
                .deck_send
                .iter()
                .take(self.aktive_kanaele)
                .all(Glaetter::ruht)
            && self
                .eq_gain
                .iter()
                .take(self.aktive_kanaele)
                .all(|baender| baender.iter().all(Glaetter::ruht))
            // Und die Blende des Isolators, aus demselben Grund und mit derselben Reichweite
            // wie die Bandfaktoren darüber.
            && self
                .eq_blende
                .iter()
                .take(self.aktive_kanaele)
                .all(Glaetter::ruht)
            // Und die Fahne im Effekt-Slot. Läuft das Echo am Sequenzer und
            // ist kein Deck geladen, risse sie nach der letzten Stimme ab —
            // genau der Abbruch, gegen den der Slot am Master sitzt (siehe
            // den Kommentar in `rendere`: „davon lebt der Übergang").
            && self.echo.ruht()
            && self.hall.ruht()
            // Und die Master-Kette - aus demselben Grund wie der Trim darueber: Ihre
            // Isolatoren klingen nach, und ihre drei Bandrampen stuenden in der Ruhe ein.
            && self.master_kette.ruht()
            // Und die zwei Cue-Glätter — aber nur, wenn es einen Cue-Weg gibt. Ohne ihn rührt
            // sie der Frame-Loop nie an; eine Rampe, die nie einen Schritt bekommt, hielte
            // diese Funktion für immer auf `false`.
            && (!self.cue_aktiv || (self.cue_mix.ruht() && self.cue_pegel.ruht() && self.cue_ausgang.ruht()))
            // Und der Booth-Pegel — mit derselben Bedingung und aus demselben Grund wie die
            // zwei Cue-Glätter darüber: Ohne Booth-Weg rührt ihn der Frame-Loop nie an, also
            // setzt `befehl` ihn dann sofort statt zu rampen, und diese Zeile fragt gar nicht
            // erst nach ihm.
            && (!self.booth_aktiv || (self.booth_gain.ruht() && self.booth_ausgang.ruht()))
    }

    /// Gibt einen Zwischenwert der Mischschleife an den Rekorder weiter.
    ///
    /// Nur Tests: Methode und Feld gibt es im Betrieb nicht, und jeder Aufruf in
    /// [`Mixer::rendere_mit_bussen_ereignissen`] steht hinter `cfg(test)`. Ohne
    /// Rekorder ist es ein Vergleich.
    #[cfg(test)]
    #[inline]
    fn notiere(&mut self, stelle: Abgriffstelle, kanal: usize, l: f32, r: f32) {
        if let Some(rekorder) = self.abgriff.as_deref_mut() {
            rekorder.nimm(stelle, kanal, l, r);
        }
    }

    /// Die Ruhe-Abkürzung hat `frames` Nullframes ausgegeben — nur Tests.
    #[cfg(test)]
    fn notiere_ruhe(&mut self, frames: usize) {
        if let Some(rekorder) = self.abgriff.as_deref_mut() {
            rekorder.ruhe(frames);
        }
    }

    /// Übergibt die Blockmesswerte an die Anzeigen.
    fn messe(
        &mut self,
        vor: &Blockpegel,
        nach: &Blockpegel,
        master: Summenpegel,
        cue: Summenpegel,
        frames: usize,
    ) {
        self.master_messung = self.master_kette.ausgang_blockende(frames);
        self.cue_messung = self.cue_ausgang.blockende(frames);
        self.booth_messung = self.booth_ausgang.blockende(frames);
        for i in 0..MAX_KANAELE {
            self.deck_pegel_vor[i].block(vor.spitze[i], vor.quadrate[i], frames);
            self.deck_pegel[i].block(nach.spitze[i], nach.quadrate[i], frames);
        }
        self.master_pegel
            .block(master.spitze, master.quadrate, frames);
        self.cue_pegelmesser.block(cue.spitze, cue.quadrate, frames);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::TrackPuffer;
    use crate::ressourcen::pcm_stream::{Quelleninfo, StreamVorhalt};
    use std::sync::Arc;

    const SR: f32 = 48_000.0;
    const KANAELE: usize = 2;

    fn test_stream(generation: u64, epoche: u64) -> Box<DeckStreamQuelle> {
        let info = Quelleninfo {
            abtastrate: 48_000,
            kanaele: 2,
            frames: Some(96_000),
        };
        let mut vorhalt = StreamVorhalt::neu(0, info).expect("gueltiger Testvorhalt");
        while vorhalt.steuerung_mut().epoche() < epoche {
            let plan = vorhalt.steuerung_mut().springen(0);
            vorhalt.plan_uebernehmen(&plan);
        }
        Box::new(DeckStreamQuelle::neu(
            generation,
            info.abtastrate,
            info.frames.unwrap(),
            vorhalt.momentaufnahme(),
        ))
    }

    /// Rendert offline in einen Puffer, ohne Soundkarte und als ein Block.
    ///
    /// Das ist bequem und für die meisten Fragen richtig — aber es ist nicht, was die
    /// Soundkarte tut.
    fn rendere(m: &mut Mixer, frames: usize) -> Vec<f32> {
        let mut puffer = vec![0.0f32; frames * KANAELE];
        m.rendere(&mut puffer, KANAELE);
        puffer
    }

    /// Rendert in Blöcken, so wie cpal es tut.
    ///
    /// Der Unterschied ist kein Detail.
    ///
    /// 480 Frames sind 10 ms bei 48 kHz.
    fn rendere_blockweise(m: &mut Mixer, frames: usize, block: usize) -> Vec<f32> {
        let mut alles = Vec::with_capacity(frames * KANAELE);
        let mut puffer = vec![0.0f32; block * KANAELE];
        let mut fertig = 0;
        while fertig < frames {
            let jetzt = block.min(frames - fertig);
            let teil = &mut puffer[..jetzt * KANAELE];
            teil.fill(0.0);
            m.rendere(teil, KANAELE);
            alles.extend_from_slice(teil);
            fertig += jetzt;
        }
        alles
    }

    fn event_b(kind: CallbackEventKind, data: CallbackData) -> CallbackEvent {
        CallbackEvent {
            data,
            identity: crate::projekt::planung::EventIdentity {
                container: crate::projekt::planung::ObjectHandle(11),
                event: crate::projekt::planung::ObjectHandle(12),
                occurrence: 3,
                loop_iteration: 4,
                sub_index: 5,
                reserved: 6,
            },
            sample_offset: 0,
            target: crate::projekt::planung::ObjectHandle(7),
            kind,
            deck_address: u8::MAX,
            muster: 0,
        }
    }

    /// Das Ende traegt dieselben Notendaten wie sein Anfang — genau so baut
    /// `spieler::emit_template` es im Betrieb. Eine leere Nutzlast gibt es dort nicht.
    fn note_daten() -> CallbackData {
        CallbackData::Note {
            pitch: 48,
            velocity: 127,
            release_velocity: 0,
            mode: CallbackNoteMode::Gate,
            vor: 0,
            silbe: 0,
            laenge: 0,
        }
    }

    fn note_an_b() -> CallbackEvent {
        event_b(
            CallbackEventKind::NoteOn,
            CallbackData::Note {
                pitch: 48,
                velocity: 127,
                release_velocity: 0,
                mode: CallbackNoteMode::Gate,
                vor: 0,
                silbe: 0,
                laenge: 0,
            },
        )
    }

    /// Eine Note auf der Bassstimme und ein Transportreset, so wie der Callback beide anwendet.
    fn wende_an_b(
        mixer: &mut Mixer,
        ereignis: CallbackEvent,
        stimme: Option<super::super::Stimme>,
    ) {
        mixer.wende_ereignis_an(
            u8::MAX,
            9,
            ereignis,
            EreignisZiel {
                stimme,
                automation: None,
                auftrag: 0,
            },
        );
    }

    fn reset_b(grund: crate::projekt::planung::ResetReason) -> CallbackEvent {
        event_b(
            CallbackEventKind::TransportReset,
            CallbackData::Reset { reason: grund },
        )
    }

    #[test]
    fn sprung_und_stopp_beenden_instanzstimmen_im_mixer() {
        use crate::projekt::planung::ResetReason;

        for grund in [ResetReason::Seek, ResetReason::Stop] {
            let mut mixer = Mixer::neu(SR);
            wende_an_b(&mut mixer, note_an_b(), Some(super::super::Stimme::Bass));
            assert_eq!(mixer.sequenzer.aktive_instanzstimmen(), 1);
            wende_an_b(&mut mixer, reset_b(grund), None);
            let _ = rendere_blockweise(&mut mixer, 2_000, 480);
            let _ = rendere(&mut mixer, 1);
            assert_eq!(
                mixer.sequenzer.aktive_instanzstimmen(),
                0,
                "{grund:?} muss seine Instanz vollstaendig ausblenden"
            );
        }
    }

    /// Der Schleifenpunkt ist nicht zu hören: Eine klingende Note klingt mit ihm Bit für Bit wie ohne ihn, und ihr
    /// Ende kommt danach wie immer. Kontrolle: Ein Sprung an derselben Stelle verändert den Klang.
    #[test]
    fn der_schleifenpunkt_laesst_klingende_noten_stehen() {
        use crate::projekt::planung::ResetReason;

        let lauf = |grund: Option<ResetReason>| {
            let mut mixer = Mixer::neu(SR);
            wende_an_b(&mut mixer, note_an_b(), Some(super::super::Stimme::Bass));
            let mut aus = rendere_blockweise(&mut mixer, 2_400, 480);
            if let Some(grund) = grund {
                wende_an_b(&mut mixer, reset_b(grund), None);
            }
            aus.extend(rendere_blockweise(&mut mixer, 2_400, 480));
            wende_an_b(
                &mut mixer,
                event_b(CallbackEventKind::NoteOff, note_daten()),
                Some(super::super::Stimme::Bass),
            );
            aus.extend(rendere_blockweise(&mut mixer, 48_000, 480));
            assert_eq!(
                mixer.sequenzer.aktive_instanzstimmen(),
                0,
                "{grund:?}: Das Notenende findet seine Instanz"
            );
            aus
        };
        let ohne = lauf(None);
        assert!(
            ohne[4_800..].iter().any(|x| x.abs() > 1e-3),
            "Kontrolle gegen Stille hinter dem Schleifenpunkt"
        );
        assert_eq!(lauf(Some(ResetReason::Loop)), ohne);
        assert_ne!(lauf(Some(ResetReason::Seek)), ohne, "Kontrolle");
    }

    /// Wer mitten in einem Ton einsteigt, hört ihn, wenn der Klang einen Ton hält: der Bass setzt ein, ein
    /// Trommelschlag nicht, und ein kurzes Sample (0,2 s) auch nicht. Kontrolle: Derselbe Anschlag als gewöhnliche
    /// Note klingt auf allen.
    #[test]
    fn ein_liegender_ton_setzt_nur_ein_wo_der_klang_ihn_haelt() {
        use super::super::Stimme;
        let klingt = |modus: CallbackNoteMode, spur: Stimme, mit_clip: bool| -> usize {
            let mut mixer = Mixer::neu(SR);
            if mit_clip {
                let track = Arc::new(TrackPuffer::fuer_test(
                    vec![0.5; 9_600].into_boxed_slice(),
                    1,
                    48_000,
                    9_600,
                ));
                let _ = mixer.sequenzer.setze_clip(spur, Some(track));
            }
            wende_an_b(
                &mut mixer,
                event_b(
                    CallbackEventKind::NoteOn,
                    CallbackData::Note {
                        pitch: 48,
                        velocity: 127,
                        release_velocity: 0,
                        mode: modus,
                        vor: 0,
                        silbe: 0,
                        laenge: 0,
                    },
                ),
                Some(spur),
            );
            mixer.sequenzer.aktive_instanzstimmen()
        };
        for (spur, mit_clip, soll) in [
            (Stimme::Bass, false, 1),
            (Stimme::Kick, false, 0),
            (Stimme::HiHat, false, 0),
            (Stimme::Bass, true, 0),
        ] {
            assert_eq!(
                klingt(CallbackNoteMode::Liegend, spur, mit_clip),
                soll,
                "{spur:?}, Aufnahme {mit_clip}"
            );
            assert_eq!(
                klingt(CallbackNoteMode::Gate, spur, mit_clip),
                1,
                "Kontrolle {spur:?}, Aufnahme {mit_clip}"
            );
        }
    }

    /// Eine lange Aufnahme setzt mitten im Stück ein, als gehaltene Note wie als Einzelschlag, eine Oktave höher nur,
    /// solange die Datei dort noch läuft. Der erste Frame ist leise (Einblendung), und wer zurückwechselt, hört die
    /// Stelle einmal. Kontrollen: Hinter dem Ende der Datei und auf einem kurzen Schlag bleibt es still.
    #[test]
    fn eine_aufnahme_setzt_mitten_im_stueck_ein() {
        use super::super::Stimme;
        let grund = super::super::sequenzer::BASIS_NOTE;
        let lauf = |frames: usize, an: CallbackEventKind, pitch: u8, vor: u32, mal: u32| {
            let mut mixer = Mixer::neu(SR);
            let track = Arc::new(TrackPuffer::fuer_test(
                vec![0.5; frames].into_boxed_slice(),
                1,
                48_000,
                frames,
            ));
            let _ = mixer.sequenzer.setze_clip(Stimme::Bass, Some(track));
            for wiederholung in 0..mal {
                let mut ereignis = event_b(
                    an,
                    CallbackData::Note {
                        pitch,
                        velocity: 127,
                        release_velocity: 0,
                        mode: CallbackNoteMode::Liegend,
                        vor,
                        silbe: 0,
                        laenge: 0,
                    },
                );
                ereignis.identity.loop_iteration = wiederholung;
                wende_an_b(&mut mixer, ereignis, Some(Stimme::Bass));
            }
            let toene = mixer.sequenzer.aktive_instanzstimmen();
            (toene, rendere(&mut mixer, 2_000))
        };
        const LANG: usize = 144_000;
        for an in [CallbackEventKind::NoteOn, CallbackEventKind::TriggerOn] {
            let (toene, aus) = lauf(LANG, an, grund, 96_000, 1);
            assert_eq!(toene, 1, "{an:?}");
            let spitze = aus.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(spitze > 1e-3, "{an:?}: es klingt");
            assert!(aus[0].abs() < 0.1 * spitze, "{an:?}: ohne Klick");
            assert_eq!(
                lauf(LANG, an, grund, 96_000, 2).0,
                1,
                "{an:?}: nicht doppelt"
            );
            // Eine Oktave höher ist die Datei nach 1,5 s zu Ende, in Originallage nach 3 s.
            assert_eq!(lauf(LANG, an, grund + 12, 96_000, 1).0, 0, "{an:?}");
            assert_eq!(lauf(LANG, an, grund + 12, 48_000, 1).0, 1, "{an:?}");
            assert_eq!(lauf(LANG, an, grund, 143_000, 1).0, 0, "{an:?}: Rest");
            assert_eq!(lauf(24_000, an, grund, 1_000, 1).0, 0, "{an:?}: Schlag");
        }
    }

    /// Im Kreis liegt keine Aufnahme über sich selbst. Eine eingefrorene Spur ist ein Einzelschlag über das ganze Muster:
    /// Kreist ein Viertel davon, schlägt sie in jeder Runde neu an, und es klingt genau eine. Was kürzer ist als der Kreis, und
    /// jeder Schlag unter einer Sekunde, klingt über die Naht hinweg aus.
    #[test]
    fn im_kreis_liegt_keine_aufnahme_ueber_sich_selbst() {
        use super::super::Stimme;
        use crate::projekt::planung::ResetReason;
        const KREIS: u32 = 96_000;
        let mit_aufnahme = |frames: usize| {
            let mut mixer = Mixer::neu(SR);
            let track = Arc::new(TrackPuffer::fuer_test(
                vec![0.5; frames].into_boxed_slice(),
                1,
                48_000,
                frames,
            ));
            let _ = mixer.sequenzer.setze_clip(Stimme::Bass, Some(track));
            mixer
        };
        let schlag = |mixer: &mut Mixer, runde: u32| {
            let mut ereignis = event_b(
                CallbackEventKind::TriggerOn,
                CallbackData::Note {
                    pitch: super::super::sequenzer::BASIS_NOTE,
                    velocity: 127,
                    release_velocity: 0,
                    mode: CallbackNoteMode::OneShot,
                    vor: 0,
                    silbe: 0,
                    laenge: 0,
                },
            );
            ereignis.identity.loop_iteration = runde;
            wende_an_b(mixer, ereignis, Some(Stimme::Bass));
        };
        let vier_runden = |grund: ResetReason| -> Vec<usize> {
            let mut mixer = mit_aufnahme(4 * KREIS as usize);
            (0..4)
                .map(|runde| {
                    if runde > 0 {
                        wende_an_b(&mut mixer, reset_b(grund), None);
                    }
                    schlag(&mut mixer, runde);
                    let _ = rendere_blockweise(&mut mixer, 480, 480);
                    mixer.sequenzer.aktive_instanzstimmen()
                })
                .collect()
        };
        assert_eq!(vier_runden(ResetReason::Kreis { frames: KREIS }), [1; 4]);
        assert_eq!(vier_runden(ResetReason::Loop), [1, 2, 3, 4], "Kontrolle");

        for (aufnahme, kreis, bleibt) in [
            (KREIS, KREIS, 0),
            (KREIS - 1, KREIS, 1),
            (47_999, 12_000, 1),
            (48_000, 12_000, 0),
        ] {
            let mut mixer = mit_aufnahme(aufnahme as usize);
            schlag(&mut mixer, 0);
            let _ = rendere_blockweise(&mut mixer, 480, 480);
            let naht = reset_b(ResetReason::Kreis { frames: kreis });
            wende_an_b(&mut mixer, naht, None);
            assert_eq!(
                mixer.sequenzer.aktive_instanzstimmen(),
                bleibt,
                "{aufnahme} Frames in einem Kreis von {kreis}"
            );
        }
    }

    /// Ein nachgeholter Schlag klingt, löst aber nichts mehr aus. Kontrollen: Der gewöhnliche Anschlag
    /// pumpt, und ohne Gruppe klingt die Aufnahme weiter.
    #[test]
    fn ein_nachgeholter_schlag_pumpt_nicht_und_schneidet_ab() {
        use super::super::Stimme;
        use super::super::sequenzer::MixBefehl;
        let aufnahme = || {
            Some(Arc::new(TrackPuffer::fuer_test(
                vec![0.5; 144_000].into_boxed_slice(),
                1,
                48_000,
                144_000,
            )))
        };
        let schlag = |mixer: &mut Mixer, spur: Stimme, nummer: u32, mode, vor: u32| {
            let mut ereignis = event_b(
                CallbackEventKind::TriggerOn,
                CallbackData::Note {
                    pitch: super::super::sequenzer::BASIS_NOTE,
                    velocity: 127,
                    release_velocity: 0,
                    mode,
                    vor,
                    silbe: 0,
                    laenge: 0,
                },
            );
            ereignis.identity.loop_iteration = nummer;
            wende_an_b(mixer, ereignis, Some(spur));
        };
        // Die Fläche hält 0,5; gemessen wird, wie weit sie nach dem Schlag der Schlüsselspur einbricht.
        let tiefster = |mode: CallbackNoteMode| -> f32 {
            let mut mixer = Mixer::neu(SR);
            let _ = mixer.sequenzer.setze_clip(Stimme::Bass, aufnahme());
            let _ = mixer.sequenzer.setze_clip(Stimme::Snare, aufnahme());
            mixer
                .sequenzer
                .mix_befehl(MixBefehl::DuckQuelle(Some(Stimme::Bass)));
            mixer
                .sequenzer
                .mix_befehl(MixBefehl::DuckTiefe(Some(Stimme::Snare), 12.0));
            mixer.sequenzer.setze_stimme_gain(Stimme::Bass, 0.0);
            schlag(&mut mixer, Stimme::Snare, 1, CallbackNoteMode::OneShot, 0);
            let vorher = rendere(&mut mixer, 9_600)[9_000].abs();
            assert!(vorher > 1e-3, "die Fläche klingt");
            schlag(&mut mixer, Stimme::Bass, 2, mode, 48_000);
            rendere(&mut mixer, 9_600)
                .iter()
                .fold(f32::MAX, |m, x| m.min(x.abs()))
                / vorher
        };
        assert!(tiefster(CallbackNoteMode::Liegend) > 0.98, "kein Pumpen");
        assert!(tiefster(CallbackNoteMode::OneShot) < 0.5, "Kontrolle");

        let rest = |gruppe: u8, spaeter: CallbackNoteMode| -> f32 {
            let mut mixer = Mixer::neu(SR);
            let _ = mixer.sequenzer.setze_clip(Stimme::Bass, aufnahme());
            for spur in [Stimme::Bass, Stimme::HiHat] {
                mixer.sequenzer.setze_choke(spur, gruppe);
            }
            schlag(
                &mut mixer,
                Stimme::Bass,
                1,
                CallbackNoteMode::Liegend,
                48_000,
            );
            schlag(&mut mixer, Stimme::HiHat, 2, spaeter, 24_000);
            rendere(&mut mixer, 9_600)[4_800..]
                .iter()
                .fold(0.0, |m: f32, x| m.max(x.abs()))
        };
        let (liegend, naht) = (CallbackNoteMode::Liegend, CallbackNoteMode::Naht);
        assert!(
            rest(1, liegend) < 1e-4,
            "abgeschnitten bleibt abgeschnitten"
        );
        assert!(
            rest(0, liegend) > 1e-3,
            "Kontrolle: ohne Gruppe klingt sie weiter"
        );
        assert!(rest(1, naht) > 1e-3, "an der Naht klingt sie aus");
    }

    #[test]
    fn legacy_rasterpause_laesst_gate_und_oneshot_ueber_callbackbloecke_klingen() {
        for (modus, an) in [
            (CallbackNoteMode::Gate, CallbackEventKind::NoteOn),
            (CallbackNoteMode::OneShot, CallbackEventKind::TriggerOn),
        ] {
            let mut mixer = Mixer::neu(SR);
            mixer.sequenzer.starte();
            mixer.halte_legacy_zeitlinie(u8::MAX);
            mixer.wende_ereignis_an(
                u8::MAX,
                9,
                event_b(
                    an,
                    CallbackData::Note {
                        pitch: 48,
                        velocity: 127,
                        release_velocity: 0,
                        mode: modus,
                        vor: 0,
                        silbe: 0,
                        laenge: 0,
                    },
                ),
                EreignisZiel {
                    stimme: Some(super::super::Stimme::Bass),
                    automation: None,
                    auftrag: 0,
                },
            );
            assert_eq!(mixer.sequenzer.aktive_instanzstimmen(), 1);

            for block in 0..3 {
                mixer.halte_legacy_zeitlinie(u8::MAX);
                let _ = rendere(&mut mixer, 64);
                assert_eq!(
                    mixer.sequenzer.aktive_instanzstimmen(),
                    1,
                    "{modus:?} wurde durch Rasterpause in Callbackblock {block} beendet"
                );
            }

            if modus == CallbackNoteMode::Gate {
                // Dieselbe Identitaet beendet das Gate.
                mixer.wende_ereignis_an(
                    u8::MAX,
                    9,
                    event_b(CallbackEventKind::NoteOff, note_daten()),
                    EreignisZiel {
                        stimme: Some(super::super::Stimme::Bass),
                        automation: None,
                        auftrag: 0,
                    },
                );
                assert_eq!(
                    mixer.sequenzer.aktive_instanzstimmen(),
                    1,
                    "NoteOff setzt das Gate zuerst in den instrumenteigenen Ausklang"
                );
            } else {
                // OneShot ignoriert TriggerOff absichtlich. Ein expliziter
                // Transportreset beendet es bei Plan-/Transportwechsel.
                mixer.wende_ereignis_an(
                    u8::MAX,
                    9,
                    event_b(CallbackEventKind::TriggerOff, note_daten()),
                    EreignisZiel {
                        stimme: Some(super::super::Stimme::Bass),
                        automation: None,
                        auftrag: 0,
                    },
                );
                assert_eq!(mixer.sequenzer.aktive_instanzstimmen(), 1);
                mixer.wende_ereignis_an(
                    u8::MAX,
                    9,
                    event_b(
                        CallbackEventKind::TransportReset,
                        CallbackData::Reset {
                            reason: crate::projekt::planung::ResetReason::Stop,
                        },
                    ),
                    EreignisZiel {
                        stimme: None,
                        automation: None,
                        auftrag: 0,
                    },
                );
            }
            // Bass verwendet per Vorgabe 80 ms ADSR-Release; ein Reset nutzt
            // dagegen die feste 8-ms-Entknackrampe. Je ein Zusatzframe deckt
            // die inklusive Nullgrenze der diskreten Rampe ab.
            let ausklang_frames = if modus == CallbackNoteMode::Gate {
                (SR * 0.080).ceil() as usize + 1
            } else {
                (SR * 0.008).ceil() as usize + 1
            };
            let _ = rendere_blockweise(&mut mixer, ausklang_frames, 480);
            assert_eq!(
                mixer.sequenzer.aktive_instanzstimmen(),
                0,
                "{modus:?} muss nach seinem fachlichen Ende aus dem Pool verschwinden"
            );
        }
    }

    #[test]
    fn automation_wirkt_nur_mit_explizitem_parameterziel() {
        let aufbau = |automation| {
            let mut mixer = Mixer::neu(SR);
            let ziel = EreignisZiel {
                stimme: Some(super::super::Stimme::Bass),
                automation,
                auftrag: 0,
            };
            mixer.wende_ereignis_an(u8::MAX, 2, note_an_b(), ziel);
            mixer.wende_ereignis_an(
                u8::MAX,
                2,
                event_b(
                    CallbackEventKind::Automation,
                    CallbackData::Automation {
                        parameter: crate::projekt::planung::ParameterHandle(3),
                        value: 0.0,
                    },
                ),
                ziel,
            );
            rendere(&mut mixer, 2_000)
        };

        let unbekannt = aufbau(None);
        let referenz = {
            let mut mixer = Mixer::neu(SR);
            mixer.wende_ereignis_an(
                u8::MAX,
                2,
                note_an_b(),
                EreignisZiel {
                    stimme: Some(super::super::Stimme::Bass),
                    automation: None,
                    auftrag: 0,
                },
            );
            rendere(&mut mixer, 2_000)
        };
        assert_eq!(
            unbekannt.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            referenz.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "ein unbekannter Handle darf keinen beliebigen Gainregler bewegen"
        );

        let gain = aufbau(Some(AutomationsZiel::StimmeGain));
        let energie = |werte: &[f32]| werte.iter().map(|v| v.abs()).sum::<f32>();
        assert!(energie(&gain) < energie(&referenz) * 0.5);
    }

    /// Ein Automationsereignis, wie der Planer es baut.
    fn automationsereignis(wert: f32) -> CallbackEvent {
        event_b(
            CallbackEventKind::Automation,
            CallbackData::Automation {
                parameter: crate::projekt::planung::ParameterHandle(5),
                value: wert,
            },
        )
    }

    /// Wieviele Frames der Fader-Glaetter braucht, bis er praktisch steht.
    /// `TAU_FADER_MS` ist eine Zeitkonstante, kein Sprung: Nach zehn
    /// Zeitkonstanten bleibt weniger als ein Zehntausendstel Rest.
    const PROBE_EINSCHWINGEN: usize = (SR * 0.001 * TAU_FADER_MS * 10.0) as usize;

    /// Eine Lane mit zwei Punkten stellt den Kanalfader.
    ///
    /// Gemessen wird blockweise, mit derselben Blockgroesse, die die
    /// Soundkarte liefert — der Glaetter rechnet je Sample, das Ereignis
    /// kommt je Block. Und gemessen wird am Glaetter, nicht am Befehl:
    /// Nur so steht fest, dass der Wert wirklich auf dem Weg gelandet ist,
    /// den auch `AudioBefehl::DeckGainDb` nimmt.
    #[test]
    fn eine_lane_stellt_kanalfader_und_send() {
        for (fader, ziel) in [
            (true, AutomationsZiel::KanalFader { deck: 1 }),
            (false, AutomationsZiel::KanalSend { deck: 1 }),
        ] {
            let mut mixer = Mixer::neu(SR);
            let vorher = if fader {
                mixer.fader[1].wert()
            } else {
                mixer.deck_send[1].wert()
            };
            for (n, wert) in [(0usize, 1.0f32), (1, 0.25)] {
                mixer.wende_ereignis_an(
                    1,
                    7,
                    automationsereignis(wert),
                    EreignisZiel {
                        stimme: None,
                        automation: Some(ziel),
                        auftrag: 0,
                    },
                );
                let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
                let jetzt = if fader {
                    mixer.fader[1].wert()
                } else {
                    mixer.deck_send[1].wert()
                };
                assert!(
                    (jetzt - wert).abs() < 1e-3,
                    "Punkt {n}: erwartet {wert}, gemessen {jetzt}"
                );
            }
            // Kontrolle: Ohne die Fahrt staende der Kanal noch auf seinem
            // Startwert — der Vergleich oben bestuende sonst von allein.
            assert!(
                (vorher - 0.25).abs() > 1e-3,
                "Startwert {vorher} liegt schon auf dem Zielwert"
            );
        }
    }

    /// Ein Deck ohne eigenen Sequenzer bekommt seine Fahrt trotzdem.
    ///
    /// Die Zeitlinienadresse eines Decks zeigt auf `sequenzer_deck[n]`, und der ist per
    /// Vorgabe `None`.
    #[test]
    fn kanalfahrt_braucht_keinen_deck_sequenzer() {
        let mut mixer = Mixer::neu(SR);
        // Vier Kanaele, damit Kanal 2 im Bild ist: Ein Glaetter, den
        // `rendere` nicht anfasst, rampt auch nicht.
        schicke(&mut mixer, AudioBefehl::KanaeleSetzen(4));
        assert!(
            mixer.sequenzer_an_adresse(2).is_none(),
            "dieser Test misst genau den Fall ohne Deck-Sequenzer"
        );
        mixer.wende_ereignis_an(
            2,
            7,
            automationsereignis(0.5),
            EreignisZiel {
                stimme: None,
                automation: Some(AutomationsZiel::KanalFader { deck: 2 }),
                auftrag: 0,
            },
        );
        let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
        assert!((mixer.fader[2].wert() - 0.5).abs() < 1e-3);
    }

    /// Der Handgriff gewinnt, bis die Spur wieder greift.
    ///
    /// Und er gewinnt, ohne dass ihm jemand Vorrang gibt: Beide schreiben dasselbe Ziel
    /// desselben Glaetters, also gilt der letzte. Genau deshalb gibt es hier keinen
    /// zweiten Zustand.
    #[test]
    fn handgriff_gewinnt_und_die_spur_nimmt_zurueck() {
        let mut mixer = Mixer::neu(SR);
        let fahre = |m: &mut Mixer, wert: f32| {
            m.wende_ereignis_an(
                0,
                7,
                automationsereignis(wert),
                EreignisZiel {
                    stimme: None,
                    automation: Some(AutomationsZiel::KanalFader { deck: 0 }),
                    auftrag: 0,
                },
            );
            let _ = rendere_blockweise(m, PROBE_EINSCHWINGEN, 480);
        };

        fahre(&mut mixer, 0.8);
        assert!((mixer.fader[0].wert() - 0.8).abs() < 1e-3);

        schicke(&mut mixer, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
        assert!(
            (mixer.fader[0].wert() - 1.0).abs() < 1e-3,
            "der Handgriff steht, gemessen {}",
            mixer.fader[0].wert()
        );

        fahre(&mut mixer, 0.3);
        assert!(
            (mixer.fader[0].wert() - 0.3).abs() < 1e-3,
            "die Spur hat wieder gegriffen, gemessen {}",
            mixer.fader[0].wert()
        );
    }

    /// Die Hand stellt Fader und Send auf 0 dB bzw. 1,0 (das ist alles, was `mischung` spiegelt); danach schreibt eine
    /// Zeitlinie 0,2 auf den Fader und 0,5 auf den Send. Der Bericht muss 0,2 und 0,5 sagen. Der Crossfader-Faktor folgt
    /// der Zuweisung: Deck A auf Seite A, Crossfader ganz bei B ergibt 0, obwohl Fader und Stellung „offen“ aussehen.
    #[test]
    fn kanal_wirksam_meldet_die_fahrt_und_den_crossfader_nicht_den_handgriff() {
        let mut mixer = Mixer::neu(SR);
        schicke(&mut mixer, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut mixer, AudioBefehl::DeckSendGain(DeckId::A, 1.0));
        let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
        let (hand_fader, hand_xfade, hand_send) = mixer.kanal_wirksam(DeckId::A).unwrap();
        assert!(
            (hand_fader - 1.0).abs() < 1e-3,
            "Kontrolle Hand: {hand_fader}"
        );
        assert!(
            (hand_send - 1.0).abs() < 1e-3,
            "Kontrolle Hand: {hand_send}"
        );
        assert!(
            hand_xfade > 0.5,
            "Crossfader in der Mitte, Deck A offen: {hand_xfade}"
        );

        for (wert, ziel) in [
            (0.2f32, AutomationsZiel::KanalFader { deck: 0 }),
            (0.5, AutomationsZiel::KanalSend { deck: 0 }),
        ] {
            mixer.wende_ereignis_an(
                0,
                7,
                automationsereignis(wert),
                EreignisZiel {
                    stimme: None,
                    automation: Some(ziel),
                    auftrag: 0,
                },
            );
        }
        let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
        let (fader, _, send) = mixer.kanal_wirksam(DeckId::A).unwrap();
        assert!(
            (fader - 0.2).abs() < 1e-3,
            "die Fahrt gilt am Fader: {fader}"
        );
        assert!((send - 0.5).abs() < 1e-3, "die Fahrt gilt am Send: {send}");

        schicke(
            &mut mixer,
            AudioBefehl::XfadeSeite(DeckId::A, XfadeSeite::A),
        );
        schicke(
            &mut mixer,
            AudioBefehl::XfadeSeite(DeckId::B, XfadeSeite::B),
        );
        schicke(&mut mixer, AudioBefehl::Crossfader { a: 0.0, b: 1.0 });
        let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
        let (_, xfade, _) = mixer.kanal_wirksam(DeckId::A).unwrap();
        assert!(
            xfade.abs() < 1e-3,
            "Seite A, Crossfader bei B: Deck A ist stumm, gemeldet {xfade}"
        );
        let (_, xfade_b, _) = mixer.kanal_wirksam(DeckId::B).unwrap();
        assert!(
            xfade_b > 0.999,
            "Kontrolle: Deck B auf Seite B bleibt offen, gemeldet {xfade_b}"
        );
    }

    /// Ein unbekannter Parameter bewegt keinen Kanal.
    ///
    /// Dieselbe Strenge wie bei den Stimmenzielen: Ohne Bindung bleibt das
    /// Ereignis wirkungslos, statt auf gut Glueck den ersten Fader zu
    /// treffen. Und dieselbe Kontrolle — mit Bindung bewegt sich etwas.
    #[test]
    fn ohne_kanalbindung_bewegt_sich_kein_fader() {
        let messe = |automation| {
            let mut mixer = Mixer::neu(SR);
            mixer.wende_ereignis_an(
                0,
                7,
                automationsereignis(0.2),
                EreignisZiel {
                    stimme: None,
                    automation,
                    auftrag: 0,
                },
            );
            let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
            mixer.fader[0].wert()
        };
        let start = Mixer::neu(SR).fader[0].wert();
        let ohne = messe(None);
        assert_eq!(ohne.to_bits(), start.to_bits(), "ohne Bindung kein Bit");
        let mit = messe(Some(AutomationsZiel::KanalFader { deck: 0 }));
        assert!((mit - 0.2).abs() < 1e-3, "Kontrolle: gemessen {mit}");
    }

    /// Ein unsinniger Wert laesst den Kanal stehen — derselbe Durchschlag
    /// wie bei `DeckGainDb` und `DeckSendGain`.
    #[test]
    fn nan_und_ein_fremder_kanal_lassen_den_fader_stehen() {
        let mut mixer = Mixer::neu(SR);
        let start = mixer.fader[0].wert();
        for (kanal, wert) in [(0u8, f32::NAN), (0, f32::INFINITY), (99, 0.1)] {
            mixer.wende_ereignis_an(
                0,
                7,
                automationsereignis(wert),
                EreignisZiel {
                    stimme: None,
                    automation: Some(AutomationsZiel::KanalFader { deck: kanal }),
                    auftrag: 0,
                },
            );
        }
        let _ = rendere_blockweise(&mut mixer, PROBE_EINSCHWINGEN, 480);
        assert_eq!(mixer.fader[0].wert().to_bits(), start.to_bits());
    }

    /// Der Insert-Slot aendert in der Vorgabe kein Bit.
    ///
    /// Verglichen wird ueber `to_bits`, nicht mit `==` — `-0.0 == 0.0` ist
    /// wahr, und der Unterschied waere unsichtbar.
    #[test]
    fn der_kanal_slot_aendert_in_der_vorgabe_kein_bit() {
        let mut ohne = Mixer::neu(SR);
        schicke(&mut ohne, AudioBefehl::KanaeleSetzen(2));
        schicke(&mut ohne, AudioBefehl::TestTon(true));
        schicke(&mut ohne, AudioBefehl::TestGainDb(-6.0));
        let a = rendere(&mut ohne, 2_000);

        let mut mit = Mixer::neu(SR);
        schicke(&mut mit, AudioBefehl::KanaeleSetzen(2));
        schicke(&mut mit, AudioBefehl::TestTon(true));
        schicke(&mut mit, AudioBefehl::TestGainDb(-6.0));
        // Der Slot wird ausdruecklich gesetzt — aber umgangen.
        schicke(
            &mut mit,
            AudioBefehl::KanalEffektSetzen {
                deck: DeckId::A,
                typ: Effekttyp::Echo,
                anteil: 0.7,
                zeit_s: 0.25,
                laenge: 0.4,
                daempfung: 0.3,
                umgangen: true,
            },
        );
        let b = rendere(&mut mit, 2_000);

        assert_eq!(a.len(), b.len());
        for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "Sample {i}: {x} gegen {y}");
        }
    }

    /// Die Kontrolle: Ein Anteil von 0,001 muss den Vergleich fallen
    /// lassen — sonst misst der Test darueber nichts.
    ///
    /// Ohne sie bestuende die Bitgleichheit auch dann, wenn der Slot gar nicht
    /// eingehaengt waere.
    #[test]
    fn ein_anteil_von_tausendstel_bricht_die_bitgleichheit() {
        let bau = |anteil: f32, umgangen: bool| {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
            schicke(&mut m, AudioBefehl::TestTon(true));
            schicke(&mut m, AudioBefehl::TestGainDb(-6.0));
            schicke(
                &mut m,
                AudioBefehl::KanalEffektSetzen {
                    deck: DeckId::A,
                    typ: Effekttyp::Echo,
                    anteil,
                    zeit_s: 0.01,
                    laenge: 0.5,
                    daempfung: 0.2,
                    umgangen,
                },
            );
            m
        };
        // Der Testton geht an den Kanaelen vorbei; damit im Kanal etwas
        // anliegt, braucht es ein Deck. Ein Dauerton reicht.
        let mut a = bau(0.0, true);
        let mut b = bau(0.001, false);
        for m in [&mut a, &mut b] {
            schicke(
                m,
                AudioBefehl::DeckLade(DeckId::A, dauerton_fuer_fx(48_000)),
            );
            schicke(m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            schicke(m, AudioBefehl::DeckPlay(DeckId::A));
        }
        let ohne = rendere(&mut a, 8_000);
        let mit = rendere(&mut b, 8_000);
        let anders = ohne
            .iter()
            .zip(mit.iter())
            .any(|(x, y)| x.to_bits() != y.to_bits());
        assert!(
            anders,
            "bei Anteil 0,001 muss sich das Signal messbar aendern"
        );
    }

    /// Der Slot findet zurueck in die Ruhe.
    #[test]
    fn der_kanal_slot_findet_zurueck_in_die_ruhe() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        schicke(
            &mut m,
            AudioBefehl::KanalEffektSetzen {
                deck: DeckId::neu(3).expect("Kanal 4"),
                typ: Effekttyp::Echo,
                anteil: 0.9,
                zeit_s: 0.02,
                laenge: 0.3,
                daempfung: 0.5,
                umgangen: false,
            },
        );
        schicke(
            &mut m,
            AudioBefehl::DeckLade(DeckId::neu(3).expect("Kanal 4"), dauerton_fuer_fx(4_800)),
        );
        schicke(
            &mut m,
            AudioBefehl::DeckPlay(DeckId::neu(3).expect("Kanal 4")),
        );
        let _ = rendere(&mut m, 4_800);
        assert!(!m.alles_ruht(), "mit klingendem Slot darf nichts ruhen");

        // Slot umgehen und die Kanalzahl verkleinern.
        schicke(
            &mut m,
            AudioBefehl::KanalEffektSetzen {
                deck: DeckId::neu(3).expect("Kanal 4"),
                typ: Effekttyp::Echo,
                anteil: 0.0,
                zeit_s: 0.02,
                laenge: 0.3,
                daempfung: 0.5,
                umgangen: true,
            },
        );
        // `DeckEntlade` gibt den Track zurueck — `schicke` verbietet das
        // zu Recht, hier ist es erwuenscht.
        let _ = m.befehl(AudioBefehl::DeckEntlade(DeckId::neu(3).expect("Kanal 4")));
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        let _ = rendere(&mut m, 48_000 * 2);
        assert!(
            m.alles_ruht(),
            "nach dem Verkleinern muss die Engine zurueck in die Ruhe finden"
        );
    }

    /// Kanäle jenseits `aktive_kanaele` werden weder gerechnet noch gefragt (`alles_ruht`), ihr
    /// Ring steht also still. Ohne Leeren käme beim Hinunter- und wieder Hinaufsetzen der
    /// Kanalzahl die Fahne von vor der Pause als Geisterecho zurück.
    ///
    /// Das Deck bleibt auf Pause (das tut `KanaeleSetzen` schon), der Slot behält seine
    /// Einstellung (Typ, Anteil, Zeit, nicht umgangen) — nur die Fahne ist weg.
    #[test]
    fn eine_kanalzahl_nach_unten_und_wieder_hinauf_weckt_keine_alte_insert_fahne() {
        let kanal4 = DeckId::neu(3).expect("Kanal 4");
        for typ in [Effekttyp::Echo, Effekttyp::Hall] {
            let bau = || {
                let mut m = Mixer::neu(SR);
                schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
                schicke(
                    &mut m,
                    AudioBefehl::KanalEffektSetzen {
                        deck: kanal4,
                        typ,
                        anteil: 1.0,
                        zeit_s: 0.25,
                        laenge: 0.5,
                        daempfung: 0.5,
                        umgangen: false,
                    },
                );
                schicke(
                    &mut m,
                    AudioBefehl::DeckLade(kanal4, dauerton_fuer_fx(4_800)),
                );
                schicke(&mut m, AudioBefehl::DeckGainDb(kanal4, 0.0));
                schicke(&mut m, AudioBefehl::DeckPlay(kanal4));
                // 0,1 s Ton: Der Ring des Slots ist gefüllt, die erste Wiederholung (Echo: nach
                // 12 000 Frames) noch nicht heraus.
                let _ = rendere_blockweise(&mut m, 4_800, 480);
                // Das Deck geht weg, wie im Betrieb: Das Entladen macht der Steuerpfad, bevor er
                // die Kanalzahl schickt. `schicke` verbietet den zurückgegebenen Track zu Recht.
                let _ = m.befehl(AudioBefehl::DeckEntlade(kanal4));
                m
            };
            let spitze = |x: &[f32]| x.iter().fold(0.0f32, |a, s| a.max(s.abs()));

            // Kontrolle: Ohne Kanalzahlwechsel klingt die Fahne nach.
            let mut ohne = bau();
            let fahne = rendere_blockweise(&mut ohne, 48_000, 480);
            assert!(
                spitze(&fahne) > 1e-3,
                "{typ:?}: das Maß sieht die Fahne nicht: {}",
                spitze(&fahne)
            );

            // Kanalzahl hinunter, eine Sekunde vergeht (Kanal 4 wird nicht gerechnet), wieder
            // hinauf. Was zwischen den beiden Befehlen aus dem Mixer kommt, ist hier ohne Belang —
            // es zählt, was danach auf dem leeren Kanal klingt.
            let mut m = bau();
            schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
            let _ = rendere_blockweise(&mut m, 48_000, 480);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
            let danach = rendere_blockweise(&mut m, 48_000, 480);
            assert_eq!(
                spitze(&danach),
                0.0,
                "{typ:?}: die eingefrorene Fahne kam nach dem Wiedereinschalten zurück"
            );
        }
    }

    /// Ein Deck-Sequenzer hinter der Kanalzahl wird nicht gerechnet. Seine Fahne speist der Mixer mit Stille, bis sie
    /// ruht - ohne einen Haufenaufruf im Callback.
    #[test]
    fn ein_deck_sequenzer_hinter_der_kanalzahl_laesst_seine_effektfahne_ausklingen() {
        use crate::projekt::{Effect, EffectKind, ObjectId, Parameters};
        let kanal3 = DeckId::neu(2).expect("Kanal 3");
        let bau = || {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
            schicke(
                &mut m,
                AudioBefehl::SeqDeckSetzen(kanal3, Some(Box::new(Sequenzer::neu(SR)))),
            );
            let echo = Effect {
                id: ObjectId("fahne".into()),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.7,
                beats: 0.125,
                length: 0.4,
                damping: 0.2,
                parameters: Parameters::new(),
            };
            let folge = crate::audio::Effektfolge::vorbereiten(
                &[echo],
                SR as u32,
                120.0,
                1,
                std::sync::Arc::default(),
            )
            .expect("eine Echo-Folge");
            let alt = m.befehl(AudioBefehl::EffektfolgeSetzen(
                crate::audio::EffektZiel::Stimme {
                    seq_deck: Some(kanal3),
                    stimme: 0,
                },
                folge,
            ));
            assert!(alt.is_none(), "die Folge wurde angenommen");
            // Ein Impuls in die Folge der Stimme 0: Ab hier haelt das Echo ihn im Ring.
            m.sequenzer_deck[kanal3.index()]
                .as_deref_mut()
                .expect("der Deck-Sequenzer liegt im Mixer")
                .effektfolge_anstossen(0, 1.0);
            m
        };
        let ruhen = |m: &Mixer| {
            m.sequenzer_deck[kanal3.index()]
                .as_deref()
                .expect("Deck-Sequenzer")
                .effektfolgen_ruhen()
        };

        // Kontrolle: Ohne Kanalzahlwechsel klingt die Fahne hoerbar nach - das Mass sieht sie.
        let mut ohne = bau();
        assert!(!ruhen(&ohne), "nach dem Impuls ruht die Folge nicht");
        let fahne = rendere_blockweise(&mut ohne, 9_600, 480);
        let spitze = |x: &[f32]| x.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!(
            spitze(&fahne) > 1e-3,
            "das Mass sieht die Fahne nicht: {}",
            spitze(&fahne)
        );

        // Kanalzahl hinunter: Kanal 3 wird nicht gerechnet, seine Fahne muss trotzdem ausklingen.
        let mut m = bau();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        assert!(
            !m.alles_ruht(),
            "eine klingende Fahne hinter der Kanalzahl ist keine Ruhe"
        );
        let mut puffer = vec![0.0f32; 480 * KANAELE];
        crate::haufenzaehler::nullen();
        for _ in 0..400 {
            puffer.fill(0.0);
            m.rendere(&mut puffer, KANAELE);
        }
        let heap = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(heap, (0, 0), "die Stille-Speisung ruft den Haufen");
        assert!(ruhen(&m), "nach vier Sekunden Stille ruht die Folge");
        assert!(m.alles_ruht(), "und der Mixer findet in die Ruhe");

        // Wieder hinauf: Auf Kanal 3 klingt nichts mehr nach.
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        let danach = rendere_blockweise(&mut m, 48_000, 480);
        assert_eq!(
            spitze(&danach),
            0.0,
            "die eingefrorene Fahne kam nach dem Wiedervergroessern zurueck"
        );
    }

    /// Das Leeren stellt die Einstellung nicht zurück.
    #[test]
    fn der_kanalzahlwechsel_laesst_die_einstellung_des_inserts_stehen() {
        let kanal4 = DeckId::neu(3).expect("Kanal 4");
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        schicke(
            &mut m,
            AudioBefehl::KanalEffektSetzen {
                deck: kanal4,
                typ: Effekttyp::Echo,
                anteil: 1.0,
                zeit_s: 0.125,
                laenge: 0.0,
                daempfung: 0.0,
                umgangen: false,
            },
        );
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        schicke(
            &mut m,
            AudioBefehl::DeckLade(kanal4, dauerton_fuer_fx(4_800)),
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(kanal4, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(kanal4));
        let aus = rendere_blockweise(&mut m, 4_800 + 9_600, 480);
        // Das Echo (6000 Frames) steht auf dem Ton: hinter dem Tonende der Gleichwert 0,5 noch einmal.
        let nach_dem_ton = &aus[2 * 4_800 + 2 * 1_200..2 * 4_800 + 2 * 3_000];
        let spitze = nach_dem_ton.iter().fold(0.0f32, |a, s| a.max(s.abs()));
        assert!(
            spitze > 0.1,
            "der Insert hat nach dem Wechsel kein Echo mehr: {spitze}"
        );
    }

    #[test]
    fn herkunft_leeres_deck_mit_echter_insertfahne_bleibt_unbekannt() {
        let mut m = Mixer::neu(SR);
        let (_, h) = super::super::herkunft::baue(117);
        m.mit_aufnahme_herkunft(h);
        schicke(
            &mut m,
            AudioBefehl::KanalEffektSetzen {
                deck: DeckId::A,
                typ: Effekttyp::Echo,
                anteil: 1.0,
                zeit_s: 0.02,
                laenge: 0.3,
                daempfung: 0.5,
                umgangen: false,
            },
        );
        schicke(
            &mut m,
            AudioBefehl::DeckLade(DeckId::A, dauerton_fuer_fx(4_800)),
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        // Der wirkliche Entladehandler entfernt die Quelle, nicht die Insertfahne.
        let _ = m.befehl(AudioBefehl::DeckEntlade(DeckId::A));
        assert!(!m.decks[0].hat_track() && !m.decks[0].laeuft());
        assert!(!m.kanalfx[0].ruht());
        assert!(!m.kanal_steht(0));
        assert!(!m.herkunft_nur_schnitt(m.stehende_kanaele()));
        let fahne = rendere_blockweise(&mut m, 4_800, 480);
        assert!(spitze(&fahne) > 1e-3, "reales PCM eines fremden Kanalrests");
        let still = Mixer::neu(SR);
        assert!(
            still.herkunft_nur_schnitt(still.stehende_kanaele()),
            "vollständige frische Kanalruhe bleibt zulässig"
        );
        assert!(
            !still.herkunft_nur_schnitt(0),
            "späterer Ruhezustand darf die tatsächliche Blockmaske nicht ersetzen"
        );
    }

    /// Ein Dauerton als Track — fuer die Slot-Tests.
    fn dauerton_fuer_fx(frames: usize) -> GeteilterTrack {
        Arc::new(TrackPuffer::fuer_test(
            vec![0.5f32; frames * 2].into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Ein frischer Sequenzer fuer ein Deck, gebaut auf dem Steuer-Pfad.
    fn deck_sequenzer() -> Box<Sequenzer> {
        Box::new(Sequenzer::neu(48_000.0))
    }

    fn deck_muster_probe(c: bool, d: bool, c_db: f32, d_db: f32) -> Mixer {
        let mut m = Mixer::neu(48_000.0);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        for (deck, an, stimme, schritte, db) in [
            (
                DeckId::neu(2).unwrap(),
                c,
                crate::audio::Stimme::Kick,
                [0, 4, 8, 12],
                c_db,
            ),
            (
                DeckId::neu(3).unwrap(),
                d,
                crate::audio::Stimme::HiHat,
                [2, 6, 10, 14],
                d_db,
            ),
        ] {
            schicke(&mut m, AudioBefehl::DeckGainDb(deck, db));
            if an {
                let mut seq = deck_sequenzer();
                for schritt in schritte {
                    seq.setze_schritt(stimme, schritt, true);
                }
                schicke(&mut m, AudioBefehl::SeqDeckSetzen(deck, Some(seq)));
            }
        }
        // Quellen- und Pegelrampen vor dem ersten Schlag einschwingen lassen.
        let _ = rendere_blockweise(&mut m, 12_000, 480);
        for (deck, an) in [(DeckId::neu(2).unwrap(), c), (DeckId::neu(3).unwrap(), d)] {
            if an {
                schicke(&mut m, SeqBefehl::Start.an(Seqadresse::Deck(deck)));
            }
        }
        m
    }

    #[test]
    fn deck_sequenzer_c_und_d_rendern_eigene_muster_genau_einmal() {
        let mut m = deck_muster_probe(true, true, 0.0, 0.0);
        assert!(
            !m.alles_ruht(),
            "laufende Instrumentenquellen halten den Mixer wach"
        );
        let decks = [DeckId::neu(2).unwrap(), DeckId::neu(3).unwrap()];
        let mut max_rms = [0.0f32; 2];
        let mut ton = Vec::with_capacity(48_000 * KANAELE);
        for _ in 0..100 {
            ton.extend_from_slice(&rendere(&mut m, 480));
            for (index, deck) in decks.iter().enumerate() {
                max_rms[index] = max_rms[index].max(m.deck_pegel(*deck).rms());
            }
        }
        assert!(rms(&ton) > 0.01, "beide Deckmuster erreichen die Ausgabe");
        for (index, deck) in decks.into_iter().enumerate() {
            assert_eq!(m.deck_sequenzer(deck).unwrap().sample(), 48_000);
            assert!(
                max_rms[index] > 0.001,
                "jeder Kanalzug meldet sein Muster im Wiedergabefenster"
            );
        }
        assert!(!m.sequenzer.laeuft(), "der globale bleibt unabhaengig");
    }

    /// Nach 8 s Stille führt der Plan die Bahn wieder (mit der Übergabe von der Hand). Kontrolle: nach 4 s
    /// Stille ruht sie noch.
    #[test]
    fn die_frist_einer_ruhe_zaehlt_auch_in_der_stille() {
        use crate::audio::geraete::{GeraeteStimme, param_index};
        let s = GeraeteStimme::DrumKick;
        let i = param_index(s, "kick.colorHz").expect("Farbe");
        let fahrt = |m: &mut Mixer, hz: f32| {
            m.sequenzer.starte_fahrt_von(
                Stimme::Kick,
                i,
                true,
                false,
                crate::projekt::planung::FAHRT_LINEAR,
                0,
                hz,
                hz,
                1.0,
                1.0,
                Herkunft {
                    muster: 2,
                    auftrag: 0,
                    lage: Herkunft::lage(0, 0),
                },
            );
        };
        let gehoert = |m: &Mixer| m.sequenzer.gehoerter_geraetewert(Stimme::Kick, i);
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        m.sequenzer
            .setze_klang(Stimme::Kick, crate::audio::Klangart::Geraet(s));
        fahrt(&mut m, 2_000.0);
        schicke_seq(
            &mut m,
            SeqBefehl::GeraetParamMaske {
                maske: 1,
                index: i,
                wert: 2_000.0,
                griff: Some(false),
                fahrt_aus: crate::commands::FahrtAus::im_muster(Some(2)),
            },
        );
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        assert!(
            m.alles_ruht(),
            "der Mixer rechnet nichts: die Blöcke der Stille stellen die Uhr"
        );
        let _ = rendere_blockweise(&mut m, (SR * 4.0) as usize, 480);
        fahrt(&mut m, 3_000.0);
        assert_eq!(
            gehoert(&m),
            Some(2_000.0),
            "Kontrolle: nach 4 s Stille ruht die Bahn noch"
        );
        let _ = rendere_blockweise(&mut m, (SR * 4.2) as usize, 480);
        assert!(m.alles_ruht(), "auch dieser Teil war Stille");
        fahrt(&mut m, 3_000.0);
        let _ = rendere_blockweise(&mut m, 1_920, 480);
        assert_eq!(
            gehoert(&m),
            Some(3_000.0),
            "nach 8 s Stille führt die Bahn wieder"
        );
    }

    #[test]
    fn der_gruppenpegel_ist_die_hand_wie_der_einzelpegel() {
        let mut m = Mixer::neu(SR);
        assert_eq!(m.sequenzer.pegel_hand_maske(), 0);
        let maske = (1u64 << Stimme::Kick.index()) | (1u64 << Stimme::Snare.index());
        assert!(
            m.befehl(
                SeqBefehl::StimmeGainMaske {
                    maske,
                    faktor: 0.5,
                    fahrt_aus: crate::commands::FahrtAus::NEIN,
                    griff: None,
                }
                .an(Seqadresse::Global)
            )
            .is_none()
        );
        assert_eq!(
            m.sequenzer.pegel_hand_maske(),
            maske,
            "der Gruppenpegel hält wie die Hand"
        );
        assert!(
            m.befehl(SeqBefehl::StimmeGain(Stimme::Bass, 0.7).an(Seqadresse::Global))
                .is_none()
        );
        assert_eq!(
            m.sequenzer.pegel_hand_maske(),
            maske | (1u64 << Stimme::Bass.index()),
            "der Einzelpegel ebenso"
        );
        assert_eq!(
            m.sequenzer.pegel_hand_maske() & (1u64 << Stimme::HiHat.index()),
            0,
            "Kontrolle: eine Stimme ausserhalb der Maske bleibt frei"
        );
        let _ = m.befehl(SeqBefehl::KlangTafel(Some(Box::default())).an(Seqadresse::Global));
        assert_eq!(
            m.sequenzer.pegel_hand_maske(),
            0,
            "die Tafel quittiert die Hand"
        );
    }

    #[test]
    fn der_pegelgriff_kommt_ueber_den_ring() {
        let mut m = Mixer::neu(SR);
        let maske = (1u64 << Stimme::Kick.index()) | (1u64 << Stimme::Snare.index());
        let pegel = |griff: Option<bool>| {
            SeqBefehl::StimmeGainMaske {
                maske,
                faktor: 0.25,
                fahrt_aus: crate::commands::FahrtAus::NEIN,
                griff,
            }
            .an(Seqadresse::Global)
        };
        assert!(m.befehl(pegel(None)).is_none());
        assert_eq!(
            m.sequenzer.pegel_griff_maske(),
            0,
            "Kontrolle: ohne griff kein Griff"
        );
        assert!(m.befehl(pegel(Some(true))).is_none());
        assert_eq!(
            m.sequenzer.pegel_griff_maske(),
            maske,
            "die Hand greift an beide Stimmen"
        );
        let _ = m.befehl(SeqBefehl::KlangTafel(Some(Box::default())).an(Seqadresse::Global));
        assert_eq!(
            m.sequenzer.pegel_griff_maske(),
            maske,
            "eine Tafel löst den Griff nicht"
        );
        assert!(m.befehl(pegel(Some(false))).is_none());
        assert_eq!(m.sequenzer.pegel_griff_maske(), 0, "das Ende lässt los");
        assert!(m.befehl(pegel(Some(true))).is_none());
        m.sequenzer.halte_an();
        assert_eq!(
            m.sequenzer.pegel_griff_maske(),
            0,
            "ein Stopp löst einen hängenden Griff"
        );
    }

    /// Hält das Stück mitten im Drop an, bricht er ab, statt in die Stille einzuschlagen. Ein Sprung und der
    /// Schleifenpunkt, auf dem ein anderes Muster einsetzt, tun ihm nichts, und der Drop des Pults hört nicht auf das
    /// Studio.
    #[test]
    fn ein_stopp_des_studios_bricht_seinen_drop_ab() {
        use super::super::dsp::{Griff, GriffDruck, GriffOrt, GriffStart};
        use crate::projekt::planung::ResetReason;
        let mut m = Mixer::neu(SR);
        for ort in GriffOrt::ALLE {
            let druck = GriffDruck {
                griff: Griff::Drop,
                staerke: 1.0,
                muster: 0,
                start: GriffStart::Sofort,
                schlaege: 0.0,
            };
            assert!(m.befehl(AudioBefehl::GriffDruecken(ort, druck)).is_none());
        }
        let drop = 1u16 << Griff::Drop as u16;
        for (reason, soll) in [
            (ResetReason::Seek, [drop, drop]),
            (ResetReason::Loop, [drop, drop]),
            (ResetReason::Stop, [0, drop]),
        ] {
            m.wende_ereignis_an(
                u8::MAX,
                1,
                event_b(
                    CallbackEventKind::TransportReset,
                    CallbackData::Reset { reason },
                ),
                EreignisZiel {
                    stimme: None,
                    automation: None,
                    auftrag: 0,
                },
            );
            assert_eq!(m.griffmasken(), soll);
        }
    }

    #[test]
    fn deck_sequenzer_kanalfader_trennen_c_und_d() {
        let mut nur_d = deck_muster_probe(false, true, 0.0, 0.0);
        let referenz = rendere_blockweise(&mut nur_d, 48_000, 480);
        let mut c_stumm = deck_muster_probe(true, true, -120.0, 0.0);
        let gemischt = rendere_blockweise(&mut c_stumm, 48_000, 480);
        assert_eq!(
            gemischt, referenz,
            "C stumm ergibt exakt den alleinigen D-Beitrag"
        );
        assert!(rms(&referenz) > 0.001);
        let mut beide = deck_muster_probe(true, true, 0.0, 0.0);
        let offen = rendere_blockweise(&mut beide, 48_000, 480);
        assert_ne!(offen, referenz, "die Kontrolle hoert die Kick von C");
        let mut nur_c = deck_muster_probe(true, false, 0.0, 0.0);
        let c = rendere_blockweise(&mut nur_c, 48_000, 480);
        let mut d_stumm = deck_muster_probe(true, true, 0.0, -120.0);
        assert_eq!(rendere_blockweise(&mut d_stumm, 48_000, 480), c);
        let mut c_leiser = deck_muster_probe(true, false, -12.0, 0.0);
        assert!(rms(&rendere_blockweise(&mut c_leiser, 48_000, 480)) < rms(&c) * 0.4);
        let mut c_basskill = deck_muster_probe(true, false, 0.0, 0.0);
        schicke(
            &mut c_basskill,
            AudioBefehl::DeckEqGain(DeckId::neu(2).unwrap(), Band::Tief, 0.0),
        );
        assert!(rms(&rendere_blockweise(&mut c_basskill, 48_000, 480)) < rms(&c) * 0.5);
    }

    #[test]
    fn deck_sequenzer_global_bleibt_ein_eigener_einfacher_beitrag() {
        let global = |m: &mut Mixer| {
            schicke_seq(m, SeqBefehl::Schritt(crate::audio::Stimme::Snare, 0, true));
            schicke_seq(m, SeqBefehl::Start);
        };
        let mut nur_global = deck_muster_probe(false, false, 0.0, 0.0);
        global(&mut nur_global);
        let referenz = rendere_blockweise(&mut nur_global, 48_000, 480);
        assert!(rms(&referenz) > 0.001);
        let mut c_stumm = deck_muster_probe(true, false, -120.0, 0.0);
        global(&mut c_stumm);
        assert_eq!(rendere_blockweise(&mut c_stumm, 48_000, 480), referenz);
        assert_eq!(c_stumm.sequenzer.sample(), 48_000);
        let mut zusammen = deck_muster_probe(true, false, 0.0, 0.0);
        global(&mut zusammen);
        assert_ne!(rendere_blockweise(&mut zusammen, 48_000, 480), referenz);
    }

    #[test]
    fn deck_sequenzer_quellenwechsel_ist_geglaettet_und_erreicht_stille() {
        let deck = DeckId::neu(2).unwrap();
        let quelle = |wert| {
            let mut seq = deck_sequenzer();
            assert!(
                seq.setze_clip(crate::audio::Stimme::Kick, Some(gleichwert(wert, 48_000)))
                    .is_none()
            );
            seq.setze_schritt(crate::audio::Stimme::Kick, 0, true);
            seq.starte();
            seq
        };
        let mut m = deck_muster_probe(false, false, 0.0, 0.0);
        schicke(&mut m, AudioBefehl::SeqDeckSetzen(deck, Some(quelle(0.25))));
        let ein = rendere_blockweise(&mut m, 2400, 128);
        let davor = ein[ein.len() - KANAELE];
        assert!(davor > 0.01, "die Quelle klingt vor dem Wechsel");
        assert!(ein[0].abs() < 0.001, "Einschalten beginnt mit einer Rampe");
        let abfall = m.befehl(AudioBefehl::SeqDeckSetzen(deck, Some(quelle(-0.25))));
        assert!(
            matches!(abfall, Some(Abfall::Sequenzer(_))),
            "Ersatz gibt den alten Kasten zurueck"
        );
        drop(abfall); // Freigabe auf dem Steuerpfad des Tests.
        let ersatz = rendere_blockweise(&mut m, 2400, 480);
        assert!(
            (ersatz[0] - davor).abs() < 0.01,
            "Ersatz beginnt am vorherigen Sample"
        );
        let davor = ersatz[ersatz.len() - KANAELE];
        assert!(davor < -0.01, "die neue Quelle ist angekommen");
        let abfall = m.befehl(AudioBefehl::SeqDeckSetzen(deck, None));
        assert!(
            matches!(abfall, Some(Abfall::Sequenzer(_))),
            "Abschalten gibt den Kasten zurueck"
        );
        drop(abfall); // Freigabe auf dem Steuerpfad des Tests.
        let aus = rendere_blockweise(&mut m, 12_000, 480);
        assert!(
            (aus[0] - davor).abs() < 0.01,
            "Ausschalten beginnt mit einer Rampe"
        );
        assert!(
            aus[aus.len() - 960..].iter().all(|s| *s == 0.0),
            "die Rampe hinterlaesst keinen DC-Rest"
        );
        assert!(m.alles_ruht(), "nach dem Ausklang darf der Mixer schlafen");
    }

    /// Eine Route Deck C → B trägt die Kick von C, einen Gleichwert (0,25 · 100/127 · 0,8 ≈ 0,157 am Abgriff: Clip, Schrittstärke, Grundpegel).
    /// Dann fällt C als Quelle weg — entnommen (`SeqDeckSetzen(C, None)`) oder hinter die Kanalzahl verkleinert (`KanaeleSetzen(2)`).
    #[test]
    fn transferquelle_faellt_weg_ohne_sprung_und_ohne_dauerstille() {
        let c = DeckId::neu(2).unwrap();
        for weg in ["entnehmen", "verkleinern"] {
            for gegenprobe in [false, true] {
                let mut m = deck_muster_probe(false, false, 0.0, 0.0);
                schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::B, 0.0));
                let mut seq = deck_sequenzer();
                assert!(
                    seq.setze_clip(crate::audio::Stimme::Kick, Some(gleichwert(0.25, 96_000)))
                        .is_none()
                );
                seq.setze_schritt(crate::audio::Stimme::Kick, 0, true);
                seq.starte();
                schicke(&mut m, AudioBefehl::SeqDeckSetzen(c, Some(seq)));
                schicke(
                    &mut m,
                    SeqBefehl::Transfer(DeckId::B, 0b1).an(Seqadresse::Deck(c)),
                );
                m.transfer_taps.quelle_weg_aus = gegenprobe;
                m.abgriff = Some(Box::new(Rekorder::neu(4, 48_000)));
                let _ = rendere_blockweise(&mut m, 9_600, 480);
                let vorher = m
                    .abgriff
                    .as_ref()
                    .unwrap()
                    .kanal(Abgriffstelle::NachFader, 1)
                    .last()
                    .copied()
                    .unwrap()[0];
                let soll = 0.25 * (100.0 / 127.0) * 0.8;
                assert!(
                    (vorher - soll).abs() < 1e-3,
                    "{weg}: die Route klingt auf B: {vorher} statt {soll}"
                );
                let abfall = match weg {
                    "entnehmen" => m.befehl(AudioBefehl::SeqDeckSetzen(c, None)),
                    _ => m.befehl(AudioBefehl::KanaeleSetzen(2)),
                };
                drop(abfall); // Freigabe auf dem Steuerpfad des Tests.
                let _ = rendere_blockweise(&mut m, 24_000, 480);
                let spur = m
                    .abgriff
                    .as_ref()
                    .unwrap()
                    .kanal(Abgriffstelle::NachFader, 1);
                let nachher = &spur[9_599..];
                let groesster = nachher
                    .windows(2)
                    .map(|w| (w[1][0] - w[0][0]).abs())
                    .fold(0.0f32, f32::max);
                if gegenprobe {
                    assert!(
                        groesster > 0.9 * soll,
                        "{weg}, Kontrolle: ohne quelle_weg springt B nur um {groesster}"
                    );
                    assert!(
                        !m.transfer_taps.idle() && !m.alles_ruht(),
                        "{weg}, Kontrolle: die stumme Route hält den Mixer wach"
                    );
                } else {
                    assert!(groesster < 0.05, "{weg}: grösster Schritt {groesster}");
                    assert!(
                        m.transfer_taps.idle(),
                        "{weg}: der Abgriff ist nach der Ausblende vergessen"
                    );
                    assert_eq!(
                        nachher.last().unwrap()[0],
                        0.0,
                        "{weg}: B gibt wieder sein Original"
                    );
                    assert!(m.alles_ruht(), "{weg}: der Mixer findet in die Ruhe");
                }
            }
        }
    }

    #[test]
    fn route_aus_einem_deck_ohne_sequenzer_laesst_das_ziel_klingen() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::B, gleichwert(0.5, 96_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::B, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::B));
        let davor = rendere_blockweise(&mut m, 9_600, 480);
        let c = DeckId::neu(2).unwrap();
        schicke(
            &mut m,
            SeqBefehl::Transfer(DeckId::B, 0b1).an(Seqadresse::Deck(c)),
        );
        assert!(
            m.transfer_taps.idle(),
            "keine Route aus einer leeren Quelle"
        );
        let danach = rendere_blockweise(&mut m, 4_800, 480);
        assert!(
            (danach[danach.len() - KANAELE] - davor[davor.len() - KANAELE]).abs() < 1e-6,
            "B klingt weiter wie vorher"
        );
        // Und hinter der Kanalzahl gilt dasselbe: Ein Deck-Sequenzer auf Kanal C, der bei zwei Kanälen nicht gerechnet
        // wird, ist keine Quelle.
        schicke(
            &mut m,
            AudioBefehl::SeqDeckSetzen(c, Some(deck_sequenzer())),
        );
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        schicke(
            &mut m,
            SeqBefehl::Transfer(DeckId::B, 0b1).an(Seqadresse::Deck(c)),
        );
        assert!(
            m.transfer_taps.idle(),
            "keine Route aus einem Deck hinter der Kanalzahl"
        );
    }

    /// Eine zu Ende gespielte Dateivorschau lässt den Mixer wieder ruhen.
    ///
    /// Die Blende gehört mit zur Ruhe — solange der Anteil nicht auf null steht, klingt noch etwas.
    #[test]
    fn eine_zu_ende_gespielte_dateivorschau_laesst_den_mixer_wieder_ruhen() {
        /// Dieselbe Datei, derselbe Befehl, nur die Blockgröße ändert sich. 15 360 Frames (320 ms) sind ein Vielfaches von
        /// 128, 480 und 1024. Zurück kommen der Mitschnitt, `fertig`, `ausgabe_aktiv` und die Ruhe nach dem Lauf.
        fn lauf(block: usize) -> (Vec<f32>, bool, bool, bool) {
            let mut m = Mixer::neu(SR);
            assert!(m.alles_ruht(), "ein frischer Mixer ruht");
            let pcm = Arc::new(TrackPuffer::aus_samples(
                vec![0.25; 2 * 2_400].into_boxed_slice(),
                2,
                48_000,
                2_400,
            ));
            let spieler = Box::new(crate::audio::DateivorschauSpieler::neu(pcm, 48_000).unwrap());
            let status = spieler.status();
            let _ = m.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
            assert!(!m.alles_ruht(), "eine spielende Vorschau ist keine Ruhe");
            // 50 ms Datei, dann höchstens 18,4 ms Blende: Nach 320 ms ist beides lange vorbei.
            let aus = rendere_blockweise(&mut m, 15_360, block);
            let stand = status.lies().unwrap();
            (aus, stand.fertig, stand.ausgabe_aktiv, m.alles_ruht())
        }

        // Der Bezug: ein Block.
        let (bezug, ..) = lauf(15_360);
        for block in [128, 480, 1024] {
            let (aus, fertig, aktiv, ruht) = lauf(block);
            assert_eq!(aus.len(), bezug.len());
            assert!(
                aus.iter()
                    .zip(&bezug)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "Blockgröße {block}: Der Klang unterscheidet sich vom Lauf mit einem Block"
            );
            assert!(fertig, "Blockgröße {block}: die Datei ist zu Ende gespielt");
            assert!(!aktiv, "Blockgröße {block}: und gibt den Ausgang frei");
            assert!(
                aus[aus.len() - 960..].iter().all(|s| *s == 0.0),
                "Blockgröße {block}: hinter Datei und Blende bleibt kein Rest stehen"
            );
            assert!(
                ruht,
                "Blockgröße {block}: hinter dem Dateiende darf der Mixer wieder schlafen"
            );
        }
    }

    /// Der Sequenzer eines Decks entsteht erst beim Umschalten.
    ///
    /// Ein Sequenzer wiegt gemessen rund ein Megabyte (`was_ein_sequenzer_wiegt`);
    /// sechzehn feste waeren 17,78 MB, und die zahlte auch, wer nie umschaltet.
    #[test]
    fn ein_deck_sequenzer_entsteht_erst_beim_umschalten() {
        use crate::haufenzaehler;

        let mut m = Mixer::neu(48_000.0);
        // Die Kontrolle zuerst: Wer nichts anfasst, bekommt keinen.
        assert!(
            m.sequenzer_deck.iter().all(Option::is_none),
            "die Vorgabe hat schon einen angelegt"
        );

        // Einmal warmlaufen, dann messen - der erste Aufbau zieht einmalige
        // Kosten mit hoch.
        drop(deck_sequenzer());
        haufenzaehler::nullen();
        let einer = deck_sequenzer();
        let kosten = haufenzaehler::gezaehlt();

        println!(
            "Ein Deck-Sequenzer kostet {:.1} kB; zwei Decks {:.2} MB, \
             sechzehn waeren {:.2} MB",
            kosten as f64 / 1024.0,
            kosten as f64 * 2.0 / (1024.0 * 1024.0),
            kosten as f64 * 16.0 / (1024.0 * 1024.0),
        );

        let abfall = m.befehl(AudioBefehl::SeqDeckSetzen(DeckId::A, Some(einer)));
        assert!(abfall.is_none(), "beim ersten Anlegen faellt nichts an");
        assert!(m.sequenzer_deck[DeckId::A.index()].is_some());

        let abfall = m.befehl(AudioBefehl::SeqDeckSetzen(
            DeckId::B,
            Some(deck_sequenzer()),
        ));
        assert!(abfall.is_none());

        // Wegnehmen gibt den Kasten heraus. Ohne das fiele rund ein Megabyte samt der
        // `Arc`s aller Clips im Callback.
        let weg = m.befehl(AudioBefehl::SeqDeckSetzen(DeckId::A, None));
        assert!(
            matches!(weg, Some(Abfall::Sequenzer(_))),
            "der alte Kasten kommt nicht ueber den Muellring zurueck"
        );
        assert!(m.sequenzer_deck[DeckId::A.index()].is_none());
        // Kontrolle: Das Wegnehmen hat das richtige Deck getroffen.
        assert!(
            m.sequenzer_deck[DeckId::B.index()].is_some(),
            "das Wegnehmen hat Deck B mitgenommen"
        );
        // Und ein zweites Wegnehmen gibt nichts heraus - kein leerer Kasten
        // im Muellring.
        assert!(
            m.befehl(AudioBefehl::SeqDeckSetzen(DeckId::A, None))
                .is_none(),
            "ein zweites Wegnehmen erfindet Abfall"
        );

        // Der Tausch: Ein neuer auf einen belegten Platz gibt den alten
        // heraus.
        let getauscht = m.befehl(AudioBefehl::SeqDeckSetzen(
            DeckId::B,
            Some(deck_sequenzer()),
        ));
        assert!(
            matches!(getauscht, Some(Abfall::Sequenzer(_))),
            "der getauschte Kasten bleibt im Callback liegen"
        );

        assert!(
            kosten > 500_000,
            "ein Sequenzer kostet nur {kosten} Byte - da stimmt die Messung nicht"
        );
    }

    /// Die Adresse trennt.
    #[test]
    fn die_adresse_trennt_den_deck_sequenzer_vom_globalen() {
        let mut m = Mixer::neu(48_000.0);
        schicke_seq(&mut m, SeqBefehl::Bpm(120.0));
        let _ = m.befehl(AudioBefehl::SeqDeckSetzen(
            DeckId::A,
            Some(deck_sequenzer()),
        ));

        schicke(
            &mut m,
            AudioBefehl::Seq(Seqadresse::Deck(DeckId::A), SeqBefehl::Bpm(140.0)),
        );

        assert!(
            (m.sequenzer.bpm() - 120.0).abs() < 1e-9,
            "der globale wurde mitverstellt: {}",
            m.sequenzer.bpm()
        );
        let eigener = m.sequenzer_deck[DeckId::A.index()]
            .as_ref()
            .expect("gerade angelegt");
        assert!(
            (eigener.bpm() - 140.0).abs() < 1e-9,
            "das Deck hat seinen Befehl nicht bekommen: {}",
            eigener.bpm()
        );
    }

    /// `Angleichen` gleicht den adressierten an.
    ///
    /// `GainDb`, `Angleichen` und `Ziel` brauchen eine eigene Pruefung je
    /// Adresse; ein BPM-Test allein belegt keine Unabhaengigkeit: Diese drei
    /// liegen nicht in `seq_an`, sondern in `seq_befehl`, weil sie Deck und
    /// Mixer anfassen.
    /// `seq_an` ist trennsicher durch Bauart, diese drei nur durch Sorgfalt.
    #[test]
    fn angleichen_trifft_den_adressierten_sequenzer() {
        let mut m = Mixer::neu(48_000.0);
        schicke_seq(&mut m, SeqBefehl::Bpm(120.0));
        let _ = m.befehl(AudioBefehl::SeqDeckSetzen(
            DeckId::B,
            Some(deck_sequenzer()),
        ));
        // Deck B braucht einen Track, sonst ist `track_rate` null und der Angleich rechnet
        // gar nicht — der Test bestuende dann auch mit der falschen Zeile.
        let _ = m.befehl(AudioBefehl::DeckLade(DeckId::B, gleichwert(0.5, 48_000)));

        // Ein Beat alle 0,5 s = 120 bpm waere der Gleichstand; 0,4 s = 150.
        schicke(
            &mut m,
            AudioBefehl::Seq(
                Seqadresse::Deck(DeckId::B),
                SeqBefehl::Angleichen {
                    deck: DeckId::B,
                    anker_s: 0.0,
                    intervall_s: 0.4,
                    grundpitch: 0.0,
                },
            ),
        );

        assert!(
            (m.sequenzer.bpm() - 120.0).abs() < 1e-9,
            "der globale wurde mitangeglichen: {}",
            m.sequenzer.bpm()
        );
        let eigener = m.sequenzer_deck[DeckId::B.index()]
            .as_ref()
            .expect("gerade angelegt");
        // 1e-3 und nicht 1e-9: Der Sequenzer haelt sein Tempo als `f32`. Bei 150 bpm sind
        // 2,2e-6 bpm rund 0,4 Nanosekunden je Schlag; das hoert niemand, und eine engere
        // Schranke pruefte den Datentyp statt die Adressierung.
        assert!(
            (eigener.bpm() - 150.0).abs() < 1e-3,
            "Deck B wurde nicht angeglichen: {}",
            eigener.bpm()
        );
    }

    /// Angleichen nimmt mitten in einer Phasenkorrektur das Grundtempo und unter Key-Lock die gehörte Stelle.
    /// Kontrollen: Ohne Grundtempo behielte der Sequenzer das verstellte Tempo; vom Lesekopf aus läge er um
    /// dessen Vorlauf daneben.
    #[test]
    fn angleichen_nimmt_grundtempo_und_gehoerte_stelle() {
        let bpm_mit = |grundpitch: f32| -> f64 {
            let mut m = Mixer::neu(48_000.0);
            let _ = m.befehl(AudioBefehl::DeckLade(DeckId::B, gleichwert(0.5, 48_000)));
            schicke(&mut m, AudioBefehl::DeckPitch(DeckId::B, 1.08));
            schicke_seq(
                &mut m,
                SeqBefehl::Angleichen {
                    deck: DeckId::B,
                    anker_s: 0.0,
                    intervall_s: 0.4,
                    grundpitch,
                },
            );
            m.sequenzer.bpm()
        };
        assert!((bpm_mit(1.0) - 150.0).abs() < 1e-3, "{}", bpm_mit(1.0));
        assert!((bpm_mit(0.0) - 162.0).abs() < 1e-3, "Kontrolle");

        // Zwei Decks auf demselben Track, eines mit Key-Lock: Angeglichen wird an dieselbe Lage.
        let lage_an = |deck: DeckId| -> (f64, f64) {
            let mut m = Mixer::neu(48_000.0);
            for d in [DeckId::A, DeckId::B] {
                let _ = m.befehl(AudioBefehl::DeckLade(d, gleichwert(0.5, 96_000)));
            }
            schicke(&mut m, AudioBefehl::DeckKeylock(DeckId::B, true));
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::B));
            schicke_seq(&mut m, SeqBefehl::Start);
            let mut puffer = vec![0.0f32; 480 * KANAELE];
            for _ in 0..63 {
                m.rendere(&mut puffer, KANAELE);
            }
            schicke_seq(
                &mut m,
                SeqBefehl::Angleichen {
                    deck,
                    anker_s: 0.0,
                    intervall_s: 0.4,
                    grundpitch: 0.0,
                },
            );
            let vorlauf = m.decks[deck.index()].position() - m.decks[deck.index()].hoerframe();
            let (schlaege, _) = m.sequenzer.taktlage().expect("der Sequenzer läuft");
            (schlaege.rem_euclid(1.0), vorlauf as f64 / 48_000.0)
        };
        let (ohne, kein_vorlauf) = lage_an(DeckId::A);
        let (mit, vorlauf_s) = lage_an(DeckId::B);
        assert_eq!(kein_vorlauf, 0.0);
        assert!(vorlauf_s > 0.015, "Kontrolle: {vorlauf_s} s Vorlauf");
        // Ein Schlag dauert 0,4 s: Zwei Promille davon sind 0,8 ms.
        assert!((ohne - mit).abs() < 0.002, "{ohne} gegen {mit} Schläge");
    }

    /// `GainDb` und `Ziel` an eine Deck-Adresse werden verworfen — nicht heimlich
    /// am globalen ausgefuehrt.
    ///
    /// Beide meinen das Pult um den globalen Sequenzer herum: seinen Pegel und den
    /// Kanal, auf den er geht. Ein Deck-Sequenzer hat beides nicht — er laeuft durch
    /// den Kanalzug seines Decks.
    #[test]
    fn gain_und_ziel_an_ein_deck_werden_verworfen() {
        let mut m = Mixer::neu(48_000.0);
        let _ = m.befehl(AudioBefehl::SeqDeckSetzen(
            DeckId::A,
            Some(deck_sequenzer()),
        ));
        // Zur Ruhe bringen, damit `ruht()` etwas aussagt.
        for _ in 0..48_000 {
            let _ = m.seq_gain.naechstes();
        }
        assert!(m.seq_gain.ruht(), "Ausgangslage: der Pegel steht");
        assert_eq!(m.seq_ziel, None, "Ausgangslage: kein Zielkanal");

        schicke(
            &mut m,
            AudioBefehl::Seq(Seqadresse::Deck(DeckId::A), SeqBefehl::GainDb(-20.0)),
        );
        schicke(
            &mut m,
            AudioBefehl::Seq(
                Seqadresse::Deck(DeckId::A),
                SeqBefehl::Ziel(Some(DeckId::B)),
            ),
        );

        assert!(
            m.seq_gain.ruht(),
            "ein Deck-GainDb hat den GLOBALEN Pegel verstellt"
        );
        assert_eq!(
            m.seq_ziel, None,
            "ein Deck-Ziel hat den GLOBALEN Ausgabekanal verstellt"
        );

        // Kontrolle: an den globalen gerichtet wirken beide.
        schicke_seq(&mut m, SeqBefehl::GainDb(-20.0));
        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::B)));
        assert!(
            !m.seq_gain.ruht(),
            "Kontrolle: der globale GainDb kommt gar nicht an"
        );
        assert_eq!(
            m.seq_ziel,
            Some(DeckId::B.index() as u8),
            "Kontrolle: das globale Ziel kommt gar nicht an"
        );
    }

    /// Ein `Angleichen` an ein Deck ohne Sequenzer wird verworfen.
    ///
    /// Das ist der Fall, den `ws::adresse` nicht pruefen kann: Der
    /// Steuer-Pfad haelt den Modus, aber sein Stand und der des Callbacks
    /// liegen bis zu einer Blockperiode auseinander.
    #[test]
    fn angleichen_ohne_deck_sequenzer_verschwindet_ohne_umweg() {
        let mut m = Mixer::neu(48_000.0);
        schicke_seq(&mut m, SeqBefehl::Bpm(120.0));
        let _ = m.befehl(AudioBefehl::DeckLade(DeckId::B, gleichwert(0.5, 48_000)));
        assert!(m.sequenzer_deck[DeckId::B.index()].is_none());

        schicke(
            &mut m,
            AudioBefehl::Seq(
                Seqadresse::Deck(DeckId::B),
                SeqBefehl::Angleichen {
                    deck: DeckId::B,
                    anker_s: 0.0,
                    intervall_s: 0.4,
                    grundpitch: 0.0,
                },
            ),
        );

        assert!(
            (m.sequenzer.bpm() - 120.0).abs() < 1e-9,
            "der globale wurde angeglichen, obwohl das Deck gemeint war: {}",
            m.sequenzer.bpm()
        );
    }

    /// Ein verworfener Befehl gibt seinen Haufen heraus.
    ///
    /// Findet er keinen Deck-Sequenzer, kehrt er zurueck — und dabei laeuft der Befehl
    /// aus dem Bereich. Ein `SeqBefehl::Clip` gibt dort seinen `Arc<TrackPuffer>` frei,
    /// ein `SeqBefehl::Spurspeicher` bis zu 256 kB Haufen.
    #[test]
    fn ein_verworfener_befehl_gibt_seinen_haufen_heraus() {
        use crate::haufenzaehler;

        let mut m = Mixer::neu(48_000.0);

        // ── Fall A: der Spurspeicher ──────────────────────────────────
        //
        // Er steht zuerst, und das ist kein Zufall. Er traegt seinen Haufen allein;
        // faellt er, wird wirklich freigegeben, und der Zaehler sieht es.
        let kasten = Box::new(crate::audio::Spurspeicher::roh(8));
        haufenzaehler::nullen();
        let abfall = m.befehl(AudioBefehl::Seq(
            Seqadresse::Deck(DeckId::B),
            SeqBefehl::Spurspeicher(kasten, 8),
        ));
        let frei = haufenzaehler::freigegeben();
        assert_eq!(frei, 0, "im Callback wurden {frei} Byte freigegeben");
        assert!(
            matches!(abfall, Some(Abfall::Spuren(_))),
            "der Spurspeicher kommt nicht ueber den Muellring zurueck"
        );

        // Die Kontrolle zur Messung selbst: Gibt der Test denselben
        // Kasten hier frei, zaehlt der Zaehler es. Ohne diese Zeile belegte
        // die Null oben nur, dass niemand hinsieht.
        haufenzaehler::nullen();
        drop(abfall);
        let echt = haufenzaehler::freigegeben();
        assert!(
            echt > 100_000,
            "der Zaehler sieht auch echte Freigaben nicht: {echt} Byte"
        );

        // ── Fall B: der Clip ──────────────────────────────────────────
        //
        // Hier zaehlt nicht die Byte-Zahl, sondern der Referenzzaehler: Ein
        // `Arc`, der im Callback dekrementiert wird, gibt bei null einen
        // ganzen Trackpuffer frei.
        let clip: crate::decode::GeteilterTrack = Arc::new(TrackPuffer::fuer_test(
            vec![0.25f32; 4_800].into_boxed_slice(),
            1,
            48_000,
            4_800,
        ));
        let zeuge = Arc::clone(&clip);
        assert_eq!(Arc::strong_count(&zeuge), 2, "Vorbedingung");

        let abfall = m.befehl(AudioBefehl::Seq(
            Seqadresse::Deck(DeckId::B),
            SeqBefehl::Clip(crate::audio::Stimme::Kick, Some(clip)),
        ));
        assert_eq!(
            Arc::strong_count(&zeuge),
            2,
            "der Arc wurde im Callback dekrementiert"
        );
        assert!(
            matches!(abfall, Some(Abfall::Track(_))),
            "der Clip kommt nicht ueber den Muellring zurueck"
        );
        drop(abfall);
        assert_eq!(
            Arc::strong_count(&zeuge),
            1,
            "der Muellring haelt den Puffer nicht"
        );
    }

    /// Ein Befehl an ein Deck ohne Sequenzer verschwindet ohne Umweg.
    ///
    /// Er geht nicht an den globalen. Das waere eine zweite Wahrheit darueber, wer
    /// gemeint ist - ein Muster fuer Deck B klaenge dann ploetzlich auf dem globalen.
    #[test]
    fn ein_befehl_an_ein_deck_ohne_sequenzer_verschwindet_ohne_umweg() {
        let mut m = Mixer::neu(48_000.0);
        schicke_seq(&mut m, SeqBefehl::Bpm(120.0));

        schicke(
            &mut m,
            AudioBefehl::Seq(Seqadresse::Deck(DeckId::B), SeqBefehl::Bpm(140.0)),
        );

        assert!(
            (m.sequenzer.bpm() - 120.0).abs() < 1e-9,
            "der Befehl ist beim globalen gelandet: {}",
            m.sequenzer.bpm()
        );
        assert!(
            m.sequenzer_deck[DeckId::B.index()].is_none(),
            "der Callback hat einen Sequenzer angelegt - das waere eine Allokation"
        );
    }

    /// `impl Into<AudioBefehl>`: So bleibt `schicke(&mut m, SeqBefehl::Start)` eine
    /// Zeile. Ein Sequenzer-Befehl an den globalen — der Fall, den fast alle Tests
    /// hier meinen.
    fn schicke_seq(m: &mut Mixer, b: SeqBefehl) {
        schicke(m, b.an(Seqadresse::Global));
    }

    fn schicke(m: &mut Mixer, b: impl Into<AudioBefehl>) {
        let b = b.into();
        let verdraengt = m.befehl(b);
        assert!(verdraengt.is_none(), "hier wird kein Track verdrängt");
    }

    /// Ein Clip auf einer Sequenzer-Stimme klingt statt der gebauten Stimme — und er
    /// klingt wirklich.
    ///
    /// Gemessen wird am Ton, nicht an einem Flag: Der Clip ist ein Gleichwert von
    /// 0,5. Die gebaute Kick ist ein abklingender Sinus und beginnt bei 0.
    #[test]
    fn der_ruhepfad_raeumt_den_schnitt_ring() {
        use crate::audio::schnitt::{BLOECKE, ringe};
        let mut m = Mixer::neu(48_000.0);
        let (mut r, s) = ringe();
        m.verbinde_schnitt(s);
        for k in 0..8u64 {
            let mut b = r.leer.pop().expect("leerer Block");
            b.ab = k * 1_000;
            b.len = 1_000;
            b.epoche = 0;
            assert!(r.voll.push(b).is_ok());
        }
        assert_eq!(r.leer.slots(), BLOECKE - 8);
        assert!(m.alles_ruht(), "nichts klingt - der Ruhe-Pfad ist dran");
        schicke(&mut m, AudioBefehl::SchnittSpringen(20_000, 1));
        let _ = rendere_blockweise(&mut m, 480, 480);
        assert_eq!(
            r.leer.slots(),
            BLOECKE,
            "alle veralteten Blöcke sind nach einem Ruhe-Callback zurück"
        );
        assert!(m.alles_ruht(), "und es ruht weiter");
    }

    #[test]
    fn ein_clip_klingt_statt_der_gebauten_stimme() {
        let mut m = Mixer::neu(48_000.0);
        schicke_seq(
            &mut m,
            SeqBefehl::Schritt(crate::audio::Stimme::Kick, 0, true),
        );
        schicke_seq(&mut m, SeqBefehl::GainDb(0.0));
        schicke_seq(&mut m, SeqBefehl::Start);
        // Blockweise rendern, so wie cpal es tut - nicht als einen Block.
        let ohne = rendere_blockweise(&mut m, 4600, 480);
        let spitze_ohne = spitze(&ohne);

        // Jetzt einen Clip auflegen: 4800 Frames Gleichwert 0,5.
        schicke_seq(&mut m, SeqBefehl::Stop);
        let clip = gleichwert(0.5, 4800);
        let verdraengt = m.seq_global(SeqBefehl::Clip(crate::audio::Stimme::Kick, Some(clip)));
        assert!(verdraengt.is_none(), "vorher lag kein Clip auf");
        schicke_seq(&mut m, SeqBefehl::Start);
        let mit = rendere_blockweise(&mut m, 4600, 480);
        let spitze_mit = spitze(&mit);

        assert!(
            spitze_mit > 0.05,
            "Der Clip muss hörbar sein, Spitze war {spitze_mit}"
        );
        // Der Gleichwert steht sofort an - die gebaute Kick nicht.
        assert!(
            spitze_mit > spitze_ohne,
            "Der Clip ({spitze_mit}) muss lauter anstehen als die gebaute Kick ({spitze_ohne})"
        );
        // Die entscheidende Messung: Was steht nach 83 Millisekunden noch?
        //
        // Ein Gleichwert-Clip steht dort unverändert.
        let spaet_mit = mit[8000].abs();
        let spaet_ohne = ohne[8000].abs();
        assert!(
            spaet_mit > 0.1,
            "Nach 83 ms muss der Clip noch stehen, war {spaet_mit}"
        );
        assert!(
            spaet_mit > spaet_ohne * 10.0,
            "Nach 83 ms: Clip {spaet_mit}, gebaute Kick {spaet_ohne} —              die gebaute Stimme muss längst abgeklungen sein"
        );
        // Und das Vorzeichen wechselt nie. Ein Sinus täte es in 1000 Frames
        // mehrfach.
        assert!(
            mit[6000] > 0.0 && mit[8000] > 0.0,
            "Ein Gleichwert-Clip wechselt nie das Vorzeichen"
        );
    }

    /// Blockweise gerendert klingt es wie am Stück.
    ///
    /// Was je Block geschieht, darf den Klang nicht ändern.
    #[test]
    fn blockweise_klingt_wie_am_stueck() {
        /// Baut zweimal denselben Aufbau — einmal am Stück, einmal in Blöcken.
        fn lauf(block: Option<usize>) -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke_seq(
                &mut m,
                SeqBefehl::Schritt(crate::audio::Stimme::Kick, 0, true),
            );
            schicke_seq(
                &mut m,
                SeqBefehl::Schritt(crate::audio::Stimme::Bass, 4, true),
            );
            schicke_seq(&mut m, SeqBefehl::GainDb(0.0));
            let _ = m.seq_global(SeqBefehl::Clip(
                crate::audio::Stimme::Kick,
                Some(gleichwert(0.5, 9600)),
            ));
            schicke_seq(&mut m, SeqBefehl::Start);
            match block {
                None => rendere(&mut m, 9600),
                Some(b) => rendere_blockweise(&mut m, 9600, b),
            }
        }

        let am_stueck = lauf(None);
        // 480 Frames sind 10 ms bei 48 kHz; 128 und 1024 decken ab, dass die Blockgrösse
        // nicht konstant sein muss.
        for block in [128, 480, 1024] {
            let geblockt = lauf(Some(block));
            assert_eq!(
                am_stueck.len(),
                geblockt.len(),
                "bei Blockgrösse {block} kam eine andere Menge Samples heraus"
            );
            let mut groesster = 0.0f32;
            let mut wo = 0;
            for (i, (a, b)) in am_stueck.iter().zip(geblockt.iter()).enumerate() {
                let d = (a - b).abs();
                if d > groesster {
                    groesster = d;
                    wo = i;
                }
            }
            assert!(
                groesster < 1e-6,
                "Blockgrösse {block}: grösster Unterschied {groesster} bei Sample {wo}                  — etwas geschieht je Block, das den Klang ändert"
            );
        }
    }

    /// Dasselbe für den Deck- und Crossfader-Pfad.
    ///
    /// `blockweise_klingt_wie_am_stueck` deckt den Sequenzer ab. Der zweite Ort, an dem
    /// je Block etwas geschieht, ist `xfade_anwenden` samt den Gain-Rampen der Decks.
    #[test]
    fn decks_blockweise_klingen_wie_am_stueck() {
        fn lauf(block: Option<usize>) -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(3));
            let a = DeckId::neu(0).expect("Kanal 0 gibt es");
            let c = DeckId::neu(2).expect("Kanal 2 gibt es");
            assert!(
                m.befehl(AudioBefehl::DeckLade(a, gleichwert(0.5, 48_000)))
                    .is_none()
            );
            assert!(
                m.befehl(AudioBefehl::DeckLade(c, gleichwert(0.3, 48_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(a, -3.0));
            schicke(&mut m, AudioBefehl::DeckGainDb(c, 0.0));
            // Kanal C wandert auf die A-Seite: So geht er durch dieselbe Zuweisungsrechnung
            // wie Deck A.
            schicke(
                &mut m,
                AudioBefehl::XfadeSeite(c, crate::server::XfadeSeite::A),
            );
            schicke(&mut m, AudioBefehl::Crossfader { a: 0.3, b: 0.7 });
            schicke(&mut m, AudioBefehl::DeckPlay(a));
            schicke(&mut m, AudioBefehl::DeckPlay(c));
            match block {
                None => rendere(&mut m, 9600),
                Some(b) => rendere_blockweise(&mut m, 9600, b),
            }
        }

        let am_stueck = lauf(None);
        for block in [128, 480, 1024] {
            let geblockt = lauf(Some(block));
            assert_eq!(
                am_stueck.len(),
                geblockt.len(),
                "bei Blockgrösse {block} kam eine andere Menge Samples heraus"
            );
            let mut groesster = 0.0f32;
            let mut wo = 0;
            for (i, (x, y)) in am_stueck.iter().zip(geblockt.iter()).enumerate() {
                let d = (x - y).abs();
                if d > groesster {
                    groesster = d;
                    wo = i;
                }
            }
            assert!(
                groesster < 1e-6,
                "Blockgrösse {block}: grösster Unterschied {groesster} bei Sample {wo} \
                 — im Deck- oder Crossfader-Pfad geschieht etwas je Block"
            );
        }
    }

    /// Der verdrängte Clip kommt zurück — sonst würde im Callback freigegeben.
    #[test]
    fn ein_zweiter_clip_gibt_den_ersten_zurueck() {
        let mut m = Mixer::neu(48_000.0);
        let erster = gleichwert(0.5, 100);
        let zeiger = Arc::as_ptr(&erster);
        assert!(
            m.seq_global(SeqBefehl::Clip(crate::audio::Stimme::Bass, Some(erster)))
                .is_none()
        );
        let Some(Abfall::Track(zurueck)) =
            m.seq_global(SeqBefehl::Clip(crate::audio::Stimme::Bass, None))
        else {
            panic!("der erste Clip muss zurueckkommen");
        };
        assert!(
            core::ptr::eq(Arc::as_ptr(&zurueck), zeiger),
            "Es muss GENAU der erste Puffer sein"
        );
        assert_eq!(
            m.sequenzer_clip_maske(),
            0,
            "danach traegt keine Stimme mehr einen Clip"
        );
    }

    /// Die Maske sagt, welche Stimmen einen Clip tragen.
    #[test]
    fn die_clip_maske_zeigt_die_richtigen_bits() {
        let mut m = Mixer::neu(48_000.0);
        assert_eq!(m.sequenzer_clip_maske(), 0);
        let _ = m.seq_global(SeqBefehl::Clip(
            crate::audio::Stimme::Snare,
            Some(gleichwert(0.2, 50)),
        ));
        assert_eq!(
            m.sequenzer_clip_maske(),
            1 << crate::audio::Stimme::Snare.index()
        );
        let _ = m.seq_global(SeqBefehl::Clip(
            crate::audio::Stimme::Bass,
            Some(gleichwert(0.2, 50)),
        ));
        assert_eq!(
            m.sequenzer_clip_maske(),
            (1 << crate::audio::Stimme::Snare.index()) | (1 << crate::audio::Stimme::Bass.index())
        );
    }

    /// Eine laufende Rampe ist Arbeit — auch wenn gerade nichts klingt.
    ///
    /// `rendere` steigt bei `alles_ruht()` aus, bevor ein einziges `naechstes()`
    /// gelaufen ist. Zaehlt ein Glaetter dort nicht mit, setzt der Befehl nur sein
    /// Ziel: Der Wert bleibt stehen und laeuft beim naechsten Ton aus dem alten los.
    #[test]
    fn jede_rampe_im_leerlauf_zaehlt_zur_arbeit_dazu() {
        for (name, b) in [
            ("Summenregler", AudioBefehl::MasterGainDb(-20.0)),
            (
                "Sequenzerpegel",
                SeqBefehl::GainDb(-20.0).an(Seqadresse::Global),
            ),
            (
                "Effekt-Send",
                AudioBefehl::EffektSetzen {
                    typ: Effekttyp::Echo,
                    send: 1.0,
                    zeit_s: 0.25,
                    laenge: 0.5,
                    daempfung: 0.0,
                },
            ),
            ("Crossfader", AudioBefehl::Crossfader { a: 0.25, b: 0.75 }),
            (
                "EQ-Band",
                AudioBefehl::DeckEqGain(DeckId::A, Band::Tief, 0.25),
            ),
            // Der Trim steht hier aus demselben Grund wie das EQ-Band: Fiele `trim` aus
            // `alles_ruht` heraus, bliebe seine Rampe in der Stille stehen - und nur dieser
            // Test merkte es.
            ("Trim", AudioBefehl::DeckTrimDb(DeckId::A, 6.0)),
            // Und der Effekt-Send je Kanal, aus genau demselben Grund: Seine Rampe wird nur in
            // `0..aktive_kanaele` gezogen, und in der Ruhe laeuft die Schleife gar nicht.
            (
                "Effekt-Send je Kanal",
                AudioBefehl::DeckSendGain(DeckId::A, 0.0),
            ),
        ] {
            let mut m = Mixer::neu(SR);
            // Die Kontrolle steht vor der Zusicherung: Ruht der frische
            // Mixer nicht, bestuende der Test unten aus dem falschen Grund.
            assert!(m.alles_ruht(), "{name}: frisch gebaut muss der Mixer ruhen");
            schicke(&mut m, b);
            assert!(
                !m.alles_ruht(),
                "{name}: eine unterwegs befindliche Rampe ist Arbeit, auch ohne Klang"
            );
        }
    }

    /// Ohne die Regel oben stuende der Master waehrend der Stille still und
    /// begaenne seine 20-ms-Rampe erst mit dem Ton — rund 100 ms lang bis zu
    /// +20 dB zu laut, und das genau nach einem Geraetewechsel.
    #[test]
    fn der_summenregler_ist_schon_unten_wenn_der_ton_einsetzt() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::MasterGainDb(-40.0));
        // Eine Sekunde Stille, blockweise wie die Soundkarte: 50
        // Zeitkonstanten, die Rampe ist laengst angekommen.
        let _ = rendere_blockweise(&mut m, SR as usize, 480);

        schicke(&mut m, AudioBefehl::TestTon(true));
        let anfang = rendere_blockweise(&mut m, (SR * 0.05) as usize, 480);
        let spaeter = rendere_blockweise(&mut m, (SR * 0.5) as usize, 480);
        let (a, s) = (spitze(&anfang), spitze(&spaeter));

        // Die Kontrolle zur Aussage: Eingeschwungen muss ueberhaupt etwas
        // zu hoeren sein, sonst waere `a <= s * 1.5` mit zwei Nullen zu haben.
        assert!(
            s > 1e-4,
            "eingeschwungen muss der Ton hoerbar sein, war {s}"
        );
        assert!(
            a <= s * 1.5,
            "der Ton setzt zu laut ein: {a} am Anfang gegen {s} eingeschwungen \
             — der Summenregler stand waehrend der Stille still"
        );
    }

    /// Die Fahne im Effekt-Slot laeuft aus, statt abzureissen.
    ///
    /// Der Slot sitzt am Master und nicht am Deck, damit das Echo eine
    /// gestoppte Quelle ueberlebt. Zaehlt `alles_ruht` das Echo nicht mit,
    /// ist genau das wieder weg: Nach der letzten Stimme wird genullt, und
    /// die Fahne reisst mitten im Signal ab.
    #[test]
    fn die_echofahne_wird_nicht_abgeschnitten() {
        // Kurze Verzoegerung, damit die Fahne im Test schnell steht.
        let effekt = AudioBefehl::EffektSetzen {
            typ: Effekttyp::Echo,
            send: 1.0,
            zeit_s: 0.02,
            laenge: 0.6,
            daempfung: 0.0,
        };
        let mut m = Mixer::neu(SR);
        schicke(&mut m, effekt);
        schicke(&mut m, AudioBefehl::TestTon(true));
        let _ = rendere_blockweise(&mut m, (SR * 0.2) as usize, 480);
        // Ton aus und ausklingen lassen, bis die Quelle wirklich still ist:
        // 0,1 s sind 12 Huellkurven-Zeitkonstanten, der Glaetter rastet ein.
        schicke(&mut m, AudioBefehl::TestTon(false));
        let _ = rendere_blockweise(&mut m, (SR * 0.1) as usize, 480);

        let fahne = rendere_blockweise(&mut m, (SR * 0.02) as usize, 480);
        assert!(
            spitze(&fahne) > 1e-4,
            "die Fahne ist abgerissen: Spitze {}",
            spitze(&fahne)
        );

        // Kontrolle: derselbe Ablauf ohne Send. Dann steht nichts im Echo,
        // und dort muss Stille sein — sonst bewiese der Test oben nur, dass
        // irgendetwas noch toent.
        let mut leer = Mixer::neu(SR);
        schicke(&mut leer, AudioBefehl::TestTon(true));
        let _ = rendere_blockweise(&mut leer, (SR * 0.2) as usize, 480);
        schicke(&mut leer, AudioBefehl::TestTon(false));
        let _ = rendere_blockweise(&mut leer, (SR * 0.1) as usize, 480);
        let still = rendere_blockweise(&mut leer, (SR * 0.02) as usize, 480);
        assert_eq!(spitze(&still), 0.0, "ohne Effekt muss es still sein");
    }

    // ── Der Effekt-Send je Kanal

    /// Ein Mixer mit zwei laufenden Sinus-Decks und einem Echo mit Fahne.
    ///
    /// `send` ist die Stellung, die beide Kanal-Sends bekommen; `None`
    /// heisst „nicht angefasst" — also der Vorgabezustand.
    fn zwei_decks_mit_echo(send: Option<f32>) -> Vec<f32> {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        for (d, hz) in [(DeckId::A, 220.0), (DeckId::B, 3300.0)] {
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, sinus_track(hz, 0.4, 96_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
            schicke(&mut m, AudioBefehl::DeckPlay(d));
        }
        schicke(
            &mut m,
            AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 1.0,
                zeit_s: 0.02,
                laenge: 0.8,
                daempfung: 0.0,
            },
        );
        if let Some(s) = send {
            for d in [DeckId::A, DeckId::B] {
                schicke(&mut m, AudioBefehl::DeckSendGain(d, s));
            }
        }
        rendere_blockweise(&mut m, 4_800, 480)
    }

    /// Die Vorgabe ist der ausdrückliche Send 1,0 — und der Befehl kommt an.
    ///
    /// Die Kanal-Sends starten auf 1,0, und `fx_l` wird aus genau denselben Summanden
    /// gebaut wie `summe_l` — nur mit einem Faktor 1,0 dazwischen.
    ///
    /// Gemessen wird am Ausgang und nicht am Zwischenwert.
    #[test]
    fn vorgabe_send_ist_eins_und_der_befehl_wirkt() {
        let vorgabe = zwei_decks_mit_echo(None);
        let gesetzt = zwei_decks_mit_echo(Some(1.0));
        assert_eq!(vorgabe.len(), gesetzt.len());
        for (i, (a, b)) in vorgabe.iter().zip(&gesetzt).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Sample {i} weicht ab: {a} statt {b}"
            );
        }

        // Kontrolle: Ein halber Send muss ankommen — sonst verglichen die
        // Zeilen oben zwei Mixer, in denen der Befehl gar nichts tut.
        let halb = zwei_decks_mit_echo(Some(0.5));
        assert!(
            halb.iter()
                .zip(&vorgabe)
                .any(|(a, b)| a.to_bits() != b.to_bits()),
            "Kontrolle: ein Send von 0,5 hat gar nichts geändert — \
             dann bewiese der Vergleich oben nichts"
        );
    }

    /// Testton, Sequenzer und Schnitt behalten ihren Weg in den Effekt.
    ///
    /// `fx_l` beginnt bei genau dem Wert, bei dem `summe_l` beginnt. Stünde dort eine
    /// Null, verlöre der Testton seinen Effekt, sobald ein Kanal-Send unter 1,0 steht —
    /// und niemand hätte das gemerkt, weil die Vorgabe 1,0 ist.
    #[test]
    fn der_testton_erreicht_den_effekt_auch_ohne_kanal() {
        let effekt = AudioBefehl::EffektSetzen {
            typ: Effekttyp::Echo,
            send: 1.0,
            zeit_s: 0.02,
            laenge: 0.6,
            daempfung: 0.0,
        };
        let mut m = Mixer::neu(SR);
        schicke(&mut m, effekt);
        for d in DeckId::alle() {
            schicke(&mut m, AudioBefehl::DeckSendGain(d, 0.0));
        }
        schicke(&mut m, AudioBefehl::TestTon(true));
        let _ = rendere_blockweise(&mut m, (SR * 0.2) as usize, 480);
        schicke(&mut m, AudioBefehl::TestTon(false));
        let _ = rendere_blockweise(&mut m, (SR * 0.1) as usize, 480);

        let fahne = rendere_blockweise(&mut m, (SR * 0.02) as usize, 480);
        assert!(
            spitze(&fahne) > 1e-4,
            "der Testton geht am Effekt vorbei, sobald die Kanal-Sends zu \
             sind: Spitze {}",
            spitze(&fahne)
        );
    }

    /// Send zu: Der Kanal ist aus der Fahne.
    ///
    /// Zwei Decks mit sehr verschiedenen Pegeln, beide gestoppt; was danach noch
    /// klingt, ist reine Echo-Fahne.
    #[test]
    fn send_null_nimmt_den_kanal_aus_der_fahne() {
        /// `paare[i]` ist `(Deck, Pegel, Send)`. Ein Deck ohne Pegel wird
        /// gar nicht erst geladen — so misst die Referenz wirklich „ohne A".
        fn fahne(paare: &[(DeckId, f32, f32)]) -> f64 {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
            schicke(
                &mut m,
                AudioBefehl::EffektSetzen {
                    typ: Effekttyp::Echo,
                    send: 1.0,
                    zeit_s: 0.05,
                    laenge: 0.8,
                    daempfung: 0.0,
                },
            );
            for &(d, _, send) in paare {
                schicke(&mut m, AudioBefehl::DeckSendGain(d, send));
            }
            // Erst die Send-Rampe auslaufen lassen, dann Ton geben. Der `Glaetter` braucht
            // rund zehn Millisekunden; wer währenddessen spielt, schiebt dem Echo einen Rest
            // des Kanals unter, und die Fahne trägt ihn mit ihrer Rückkopplung sekundenlang
            // weiter.
            let _ = rendere_blockweise(&mut m, (SR * 0.1) as usize, 480);
            for &(d, pegel, _) in paare {
                if pegel <= 0.0 {
                    continue;
                }
                assert!(
                    m.befehl(AudioBefehl::DeckLade(d, gleichwert(pegel, 96_000)))
                        .is_none()
                );
                schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
                schicke(&mut m, AudioBefehl::DeckPlay(d));
            }
            // Erst spielen lassen, damit die Fahne steht …
            let _ = rendere_blockweise(&mut m, (SR * 0.4) as usize, 480);
            // … dann beide Quellen wegnehmen und die Hüllkurven auslaufen
            // lassen. Was danach kommt, kann nur noch aus dem Echo stammen.
            for &(d, _, _) in paare {
                schicke(&mut m, AudioBefehl::DeckStop(d));
            }
            let _ = rendere_blockweise(&mut m, (SR * 0.1) as usize, 480);
            rms(&rendere_blockweise(&mut m, (SR * 0.1) as usize, 480))
        }

        // Bewusst leise: Ein Gleichwert im Echo summiert sich mit der Rückkopplung auf
        // `x/(1−g)`, und ein Ausgang am Anschlag misst nichts mehr.
        let a_laut = 0.2;
        let b_leise = 0.02;
        let ohne_a = fahne(&[(DeckId::A, 0.0, 1.0), (DeckId::B, b_leise, 1.0)]);
        let a_stumm = fahne(&[(DeckId::A, a_laut, 0.0), (DeckId::B, b_leise, 1.0)]);
        let beide = fahne(&[(DeckId::A, a_laut, 1.0), (DeckId::B, b_leise, 1.0)]);

        assert!(ohne_a > 1e-5, "die Referenzfahne ist leer: {ohne_a}");
        // 1. Mit Send 0 trägt A nichts zur Fahne bei — sie ist die von B
        //    allein. Ein Prozent Spielraum für die Hüllkurve beim Stoppen.
        let abweichung = (a_stumm - ohne_a).abs() / ohne_a;
        assert!(
            abweichung < 0.01,
            "Deck A steht auf Send 0 und ist trotzdem in der Fahne: \
             {a_stumm:.6} gegen {ohne_a:.6} ohne A ({:.1} %)",
            abweichung * 100.0
        );
        // 2. Kontrolle: Mit Send 1 ist A sehr wohl darin.
        assert!(
            beide > ohne_a * 5.0,
            "Kontrolle: mit Send 1 klingt die Fahne wie ohne A \
             ({beide:.6} gegen {ohne_a:.6}) — dann prüft Punkt 1 nichts"
        );
    }

    /// Ein Track mit konstantem Gleichwert — so ist die Summe leicht prüfbar.
    fn gleichwert(pegel: f32, frames: usize) -> GeteilterTrack {
        Arc::new(TrackPuffer::fuer_test(
            vec![pegel; frames * 2].into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Ein lebendes Testsignal: 440 Hz, sonst nichts.
    ///
    /// `gleichwert` ist Gleichspannung, und der Lastfall des Budgettests stellt den
    /// Filter-Sweep auf 0,4. Das ist nach `dsp::sweep::abbildung` ein Hochpass -
    /// Gleichspannung kommt dort nicht durch.
    fn sinuston(pegel: f32, frames: usize) -> GeteilterTrack {
        let mut daten = vec![0.0f32; frames * 2];
        let k = std::f32::consts::TAU * 440.0 / 48_000.0;
        for i in 0..frames {
            let v = pegel * (k * i as f32).sin();
            daten[i * 2] = v;
            daten[i * 2 + 1] = v;
        }
        Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Legt auf beide Decks denselben Gleichwert und startet sie.
    fn zwei_decks(m: &mut Mixer, pegel: f32) {
        zwei_decks_lang(m, pegel, 48_000);
    }

    /// Wie [`zwei_decks`], aber mit wählbarer Tracklänge.
    ///
    /// `take(VORGABE_KANAELE)` und nicht `alle()`: Das wären sechzehn Kennungen, und
    /// geladen werden hier zwei Decks.
    fn zwei_decks_lang(m: &mut Mixer, pegel: f32, frames: usize) {
        for d in DeckId::alle().into_iter().take(VORGABE_KANAELE) {
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, gleichwert(pegel, frames)))
                    .is_none()
            );
            schicke(m, AudioBefehl::DeckGainDb(d, 0.0));
            schicke(m, AudioBefehl::DeckPlay(d));
        }
    }

    fn spitze(puffer: &[f32]) -> f32 {
        puffer.iter().fold(0.0f32, |x, s| x.max(s.abs()))
    }

    // ── Ein ruhendes Deck rechnet nicht ─────────────────────────────────

    /// Ein laufendes Deck neben fuenfzehn pausierten kostet einen
    /// Lesekopf-Aufruf je Frame.
    ///
    /// Gezaehlt wird der Wandlerkern (`audio::dsp::kern_rufe`, thread-lokal, nur im
    /// Test-Build): ein Aufruf je Frame und rechnendem Deck, beide Kanaele zusammen.
    #[test]
    fn fuenfzehn_pausierte_decks_kosten_keinen_interpolator() {
        use crate::audio::dsp::{kern_rufe, kern_rufe_nullen};

        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
        for d in DeckId::alle() {
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, gleichwert(0.2, 480_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
            schicke(&mut m, AudioBefehl::DeckPitch(d, 1.02));
            schicke(&mut m, AudioBefehl::DeckPlay(d));
        }
        // Alle sechzehn laufen: So sieht die Rechnung ohne Ruhe aus.
        let _ = rendere(&mut m, 480);
        kern_rufe_nullen();
        let _ = rendere(&mut m, 1_000);
        let alle = kern_rufe();
        assert_eq!(
            alle,
            1_000 * MAX_KANAELE as u32,
            "sechzehn laufende Decks muessen sechzehnmal rechnen"
        );

        // Fuenfzehn pausieren und ausklingen lassen (Huelle tau = 8 ms).
        for d in DeckId::alle().into_iter().skip(1) {
            schicke(&mut m, AudioBefehl::DeckPause(d));
        }
        let _ = rendere(&mut m, 4_800);

        kern_rufe_nullen();
        let block = rendere(&mut m, 1_000);
        assert_eq!(
            kern_rufe(),
            1_000,
            "ein laufendes Deck, also ein Kernaufruf je Frame"
        );
        // Kontrolle: Das eine Deck laeuft wirklich noch. Sonst waere die
        // Zahl oben nur die Stille von sechzehn stehenden Decks.
        assert!(
            spitze(&block) > 0.01,
            "das laufende Deck muss klingen, gemessen {}",
            spitze(&block)
        );
    }

    /// Sechzehn Decks, Stereo, Blöcke zu 480 Frames (10 ms bei 48 kHz), jedes Deck liest denselben Puffer. Sechs
    /// Fälle: gleiche Rate (Durchreichen), 44,1 → 48 kHz (Zeilenpfad, Skala 1), 96 → 48 kHz (gedehnt, Skala 0,5, die
    /// volle Dehnung), 48 kHz mit Pitch 1,4 (gedehnt nach der 20-kHz-Regel), 96 → 48 kHz mit Pitch 1,4 und 192 → 48
    /// kHz (Skala 0,25, 480 Taps).
    ///
    /// Das Testprofil ist kein Release: `opt-level = 1` für den eigenen Code, ohne LTO.
    #[test]
    #[ignore = "Nur messen: Kosten der Deckwandlung bei 16 Decks, mit --ignored --nocapture"]
    fn messlauf_kosten_der_deckwandlung_bei_sechzehn_decks() {
        const BLOCK: usize = 480;
        const BLOECKE: usize = 800;
        let faelle: [(&str, u32, f64); 6] = [
            ("gleiche Rate (Durchreichen)", 48_000, 1.0),
            ("44,1 -> 48 kHz (Zeilenpfad)", 44_100, 1.0),
            ("96 -> 48 kHz (gedehnt, Skala 0,5)", 96_000, 1.0),
            ("48 kHz, Pitch 1,4 (gedehnt, 20-kHz-Regel)", 48_000, 1.4),
            (
                "96 -> 48 kHz, Pitch 1,4 (gedehnt, schwerster Fall)",
                96_000,
                1.4,
            ),
            ("192 -> 48 kHz (gedehnt, Skala 0,25)", 192_000, 1.0),
        ];
        for (name, rate, pitch) in faelle {
            // Zwölf Sekunden Material: Auch bei Pitch 1,4 reichen 800 Blöcke (8 s) nicht ans Ende.
            let frames = rate as usize * 12;
            let daten: Vec<f32> = (0..frames * 2)
                .map(|i| ((i / 2) as f32 * 0.05).sin() * 0.2)
                .collect();
            let track: GeteilterTrack = Arc::new(TrackPuffer::fuer_test(
                daten.into_boxed_slice(),
                2,
                rate,
                frames,
            ));
            for mit_bank in [false, true] {
                crate::audio::dsp::bank_tabelle_ausschalten(!mit_bank);
                let mut m = Mixer::neu(SR);
                schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
                for d in DeckId::alle() {
                    assert!(
                        m.befehl(AudioBefehl::DeckLade(d, Arc::clone(&track)))
                            .is_none()
                    );
                    schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
                    if pitch != 1.0 {
                        schicke(&mut m, AudioBefehl::DeckPitch(d, pitch));
                    }
                    schicke(&mut m, AudioBefehl::DeckPlay(d));
                }
                crate::audio::dsp::bank_tabelle_ausschalten(false);
                let mut puffer = vec![0.0f32; BLOCK * KANAELE];
                for _ in 0..100 {
                    m.rendere(&mut puffer, KANAELE);
                }
                let mut zeiten = Vec::with_capacity(BLOECKE);
                for _ in 0..BLOECKE {
                    let t0 = std::time::Instant::now();
                    m.rendere(&mut puffer, KANAELE);
                    zeiten.push(t0.elapsed().as_secs_f64() * 1e6);
                }
                zeiten.sort_by(f64::total_cmp);
                let periode_us = BLOCK as f64 / f64::from(SR) * 1e6;
                let mittel = zeiten.iter().sum::<f64>() / zeiten.len() as f64;
                let median = zeiten[zeiten.len() / 2];
                let p99 = zeiten[zeiten.len() * 99 / 100];
                println!(
                    "MESSUNG Deckkosten, 16 Decks, {name}, {}: Mittel {mittel:.0} us ({:.1} % der Periode von {periode_us:.0} us), \
                     Median {median:.0} us ({:.1} %), p99 {p99:.0} us ({:.1} %), groesster {:.0} us",
                    if mit_bank { "Bank" } else { "Gather" },
                    100.0 * mittel / periode_us,
                    100.0 * median / periode_us,
                    100.0 * p99 / periode_us,
                    zeiten[zeiten.len() - 1]
                );
            }
        }
    }

    /// Sechzehn Decks laden denselben Puffer, alle mit Key-Lock und pausiert; nach drei ruhenden
    /// Blöcken starten alle sechzehn im selben Block (`DeckPlay` je Deck). Gemessen werden die
    /// Zeit des Startblocks (480 Frames, 10 ms bei 48 kHz), des zweiten Blocks (er trägt den
    /// ersten Analysesprung) und eines ruhigen Blocks im eingeschwungenen Lauf (Block 40 bis 99,
    /// Median und größter), je Fall als Median über 25 frische Mixer — dazu die Lesungen (Kernrufe)
    /// im Startblock. Der Startblock trägt den ganzen Vorlauf des Dehners (16 Decks × 1024 bis 1536
    /// Lesungen), der ruhige Block nur seinen Anteil am Fortlauf.
    #[test]
    #[ignore = "Nur messen: Key-Lock-Anlauf bei 16 Decks, mit --ignored --nocapture"]
    fn messlauf_key_lock_anlauf_bei_sechzehn_decks() {
        use crate::audio::dsp::{bank_rufe, bank_rufe_nullen, kern_rufe, kern_rufe_nullen};
        const BLOCK: usize = 480;
        const VERSUCHE: usize = 25;
        let faelle: [(&str, u32, f64); 5] = [
            ("44,1 -> 48 kHz (Zeilenpfad), Tempo 1,0", 44_100, 1.0),
            ("44,1 -> 48 kHz (Zeilenpfad), Tempo 1,5", 44_100, 1.5),
            ("96 -> 48 kHz (gedehnt, Skala 0,5), Tempo 1,0", 96_000, 1.0),
            (
                "48 kHz, gleiche Rate (Durchreichen), Tempo 1,0",
                48_000,
                1.0,
            ),
            (
                "192 -> 48 kHz (gedehnt, Skala 0,25), Tempo 2,0",
                192_000,
                2.0,
            ),
        ];
        let median = |v: &mut Vec<f64>| {
            v.sort_by(f64::total_cmp);
            v[v.len() / 2]
        };
        let periode_us = BLOCK as f64 / f64::from(SR) * 1e6;
        for (name, rate, pitch) in faelle {
            let frames = rate as usize * 6;
            let daten: Vec<f32> = (0..frames * 2)
                .map(|i| ((i / 2) as f32 * 0.05).sin() * 0.2)
                .collect();
            let track: GeteilterTrack = Arc::new(TrackPuffer::fuer_test(
                daten.into_boxed_slice(),
                2,
                rate,
                frames,
            ));
            for mit_bank in [false, true] {
                let (mut start, mut zweiter, mut ruhig, mut ruhig_max) =
                    (Vec::new(), Vec::new(), Vec::new(), Vec::new());
                let mut lesungen = 0u32;
                for versuch in 0..=VERSUCHE {
                    crate::audio::dsp::bank_tabelle_ausschalten(!mit_bank);
                    let mut m = Mixer::neu(SR);
                    schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
                    for d in DeckId::alle() {
                        assert!(
                            m.befehl(AudioBefehl::DeckLade(d, Arc::clone(&track)))
                                .is_none()
                        );
                        schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
                        schicke(&mut m, AudioBefehl::DeckKeylock(d, true));
                        if pitch != 1.0 {
                            schicke(&mut m, AudioBefehl::DeckPitch(d, pitch));
                        }
                    }
                    crate::audio::dsp::bank_tabelle_ausschalten(false);
                    let mut puffer = vec![0.0f32; BLOCK * KANAELE];
                    for _ in 0..3 {
                        m.rendere(&mut puffer, KANAELE);
                    }
                    for d in DeckId::alle() {
                        schicke(&mut m, AudioBefehl::DeckPlay(d));
                    }
                    let mut zeit = |m: &mut Mixer| {
                        let t0 = std::time::Instant::now();
                        m.rendere(&mut puffer, KANAELE);
                        t0.elapsed().as_secs_f64() * 1e6
                    };
                    kern_rufe_nullen();
                    bank_rufe_nullen();
                    let erster = zeit(&mut m);
                    let gelesen = kern_rufe() + bank_rufe();
                    let zweiter_block = zeit(&mut m);
                    for _ in 2..40 {
                        let _ = zeit(&mut m);
                    }
                    let mut stetig: Vec<f64> = (40..100).map(|_| zeit(&mut m)).collect();
                    stetig.sort_by(f64::total_cmp);
                    if versuch > 0 {
                        start.push(erster);
                        zweiter.push(zweiter_block);
                        ruhig.push(stetig[stetig.len() / 2]);
                        ruhig_max.push(stetig[stetig.len() - 1]);
                        lesungen = gelesen;
                    }
                }
                let (s, z, r, rm) = (
                    median(&mut start),
                    median(&mut zweiter),
                    median(&mut ruhig),
                    median(&mut ruhig_max),
                );
                println!(
                    "MESSUNG Key-Lock-Anlauf, 16 Decks, {name}, {}: Startblock {s:.0} us ({:.1} % der Periode von {periode_us:.0} us), \
                     zweiter Block {z:.0} us ({:.1} %), ruhiger Block {r:.0} us (groesster {rm:.0} us), Startblock/ruhig {:.2}, \
                     Lesungen im Startblock {lesungen}",
                    if mit_bank { "Bank" } else { "Gather" },
                    100.0 * s / periode_us,
                    100.0 * z / periode_us,
                    s / r
                );
            }
        }
    }

    /// `KanaeleSetzen` auf einen Kanal löscht die Fahne jedes abgeschalteten Kanals, der nicht ruht
    /// (`KanalFx::leeren`): das Echo in O(1), den Hall mit `fill` über seine zwölf Ringe je Seite
    /// (rund 110 KB je Hall bei 48 kHz, 1,6 MB für fünfzehn). Gemessen wird kalt — vor jedem Versuch
    /// verdrängt ein 64-MB-Durchlauf die Caches —, und zwar (a) der ganze Befehl am Mixer mit
    /// fünfzehn Kanälen, deren Hall nach dem Entladen noch klingt, und (b) `Hall::leeren` allein für
    /// fünfzehn Instanzen. Verglichen wird mit der kleinsten Periode, die diese Engine kennt (128
    /// Frames, 2,67 ms bei 48 kHz), und mit 480 Frames (10 ms).
    #[test]
    #[ignore = "Nur messen: Hall::leeren bei 15 Kanaelen, mit --ignored --nocapture"]
    fn messlauf_hall_leeren_beim_kanalzahlwechsel() {
        use crate::audio::dsp::Hall;
        const VERSUCHE: usize = 30;
        let mut kalt = vec![1u8; 64 << 20];
        let mut verdraenge = || {
            // Jede vierte Cachezeile anfassen, damit der Durchlauf nicht selbst die Zeit frisst.
            let mut summe = 0u8;
            for i in (0..kalt.len()).step_by(256) {
                kalt[i] = kalt[i].wrapping_add(1);
                summe = summe.wrapping_add(kalt[i]);
            }
            std::hint::black_box(summe);
        };
        let (mut befehl_us, mut hall_us) = (Vec::new(), Vec::new());
        for versuch in 0..=VERSUCHE {
            // (a) der ganze Befehl am Mixer
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
            for i in 1..MAX_KANAELE {
                let d = DeckId::neu(i as u8).expect("Kanal");
                schicke(
                    &mut m,
                    AudioBefehl::KanalEffektSetzen {
                        deck: d,
                        typ: Effekttyp::Hall,
                        anteil: 1.0,
                        zeit_s: 0.25,
                        laenge: 1.0,
                        daempfung: 0.5,
                        umgangen: false,
                    },
                );
                schicke(&mut m, AudioBefehl::DeckLade(d, dauerton_fuer_fx(2_400)));
                schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
                schicke(&mut m, AudioBefehl::DeckPlay(d));
            }
            let _ = rendere_blockweise(&mut m, 4_800, 480);
            for i in 1..MAX_KANAELE {
                let d = DeckId::neu(i as u8).expect("Kanal");
                let _ = m.befehl(AudioBefehl::DeckEntlade(d));
            }
            let _ = rendere_blockweise(&mut m, 480, 480);
            verdraenge();
            let t0 = std::time::Instant::now();
            let verdraengt = m.befehl(AudioBefehl::KanaeleSetzen(1));
            let befehl = t0.elapsed().as_secs_f64() * 1e6;
            assert!(verdraengt.is_none());
            // (b) fünfzehn Hall-Instanzen, gefüllt, dann kalt gelöscht
            let mut halls: Vec<Hall> = (0..15).map(|_| Hall::neu(SR)).collect();
            for h in &mut halls {
                for n in 0..6_000 {
                    let _ = h.schritt(if n < 2_400 { 0.5 } else { 0.0 }, 0.0);
                }
            }
            assert!(halls.iter().all(|h| !h.ruht()), "der Hall klingt noch");
            verdraenge();
            let t1 = std::time::Instant::now();
            for h in &mut halls {
                h.leeren();
            }
            let nur_hall = t1.elapsed().as_secs_f64() * 1e6;
            assert!(halls.iter().all(Hall::ruht));
            if versuch > 0 {
                befehl_us.push(befehl);
                hall_us.push(nur_hall);
            }
        }
        befehl_us.sort_by(f64::total_cmp);
        hall_us.sort_by(f64::total_cmp);
        let klein_us = 128.0 / f64::from(SR) * 1e6;
        let gemessen_us = 480.0 / f64::from(SR) * 1e6;
        for (name, v) in [
            (
                "KanaeleSetzen(1) am Mixer, 15 klingende Hall-Slots",
                &befehl_us,
            ),
            ("Hall::leeren, 15 Instanzen allein", &hall_us),
        ] {
            let (med, groesst) = (v[v.len() / 2], v[v.len() - 1]);
            println!(
                "MESSUNG Hall-Loeschen kalt, {name}: Median {med:.0} us ({:.1} % der kleinsten Periode von {klein_us:.0} us, {:.1} % der gemessenen von {gemessen_us:.0} us), groesster {groesst:.0} us ({:.1} % / {:.1} %)",
                100.0 * med / klein_us,
                100.0 * med / gemessen_us,
                100.0 * groesst / klein_us,
                100.0 * groesst / gemessen_us
            );
        }
    }

    /// Der Ausklang wird vollstaendig gerechnet.
    ///
    /// Die Abkuerzung greift erst, wenn die Huelle auf exakt null steht. Wer
    /// beim Druck auf Pause abschneidet, baut sich den Knacks ein, den die
    /// Huelle gerade verhindern soll.
    #[test]
    fn der_ausklang_wird_vollstaendig_gerechnet() {
        use crate::audio::dsp::{kern_rufe, kern_rufe_nullen};

        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 480_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        // Pitch 1,02: gleiche Rate und Tempo 1,0 reichten durch und riefen den Kern nie.
        schicke(&mut m, AudioBefehl::DeckPitch(DeckId::A, 1.02));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere(&mut m, 480);

        schicke(&mut m, AudioBefehl::DeckPause(DeckId::A));
        kern_rufe_nullen();
        // Eine halbe Millisekunde nach dem Pausenbefehl: Die Huelle (tau
        // 8 ms) ist noch weit oben, es muss gerechnet werden.
        let block = rendere(&mut m, 24);
        assert_eq!(kern_rufe(), 24, "der Ausklang wird gerechnet");
        assert!(
            spitze(&block) > 0.01,
            "und er ist zu hoeren: {}",
            spitze(&block)
        );

        // Und danach ist Ruhe - ohne dass jemand nachhelfen muesste.
        let _ = rendere(&mut m, 4_800);
        kern_rufe_nullen();
        let stille = rendere(&mut m, 480);
        assert_eq!(kern_rufe(), 0, "ausgeklungen heisst ausgerechnet");
        // Nicht `== 0.0`: Das Deck gibt null, aber Isolator und Filter klingen als
        // IIR-Zustand exponentiell aus und erreichen die Null nie exakt (sie werden nur
        // subnormal).
        assert!(
            spitze(&stille) < 1e-4,
            "und praktisch still, gemessen {}",
            spitze(&stille)
        );
    }

    /// Nach dem Wiederanlauf spielt das Deck an derselben Stelle weiter.
    ///
    /// Die Abkuerzung darf den Lesezeiger nicht bewegen - sonst huepfte
    /// jedes pausierte Deck davon, und niemand saehe es, bis er wieder
    /// startet.
    #[test]
    fn nach_der_pause_laeuft_es_positionsgenau_weiter() {
        let mut m = Mixer::neu(SR);
        // Eine Rampe als Material: Jede Stelle hat ihren eigenen Wert.
        let frames = 480_000usize;
        let mut daten = vec![0.0f32; frames * 2];
        for i in 0..frames {
            let v = (i % 1000) as f32 / 1000.0;
            daten[i * 2] = v;
            daten[i * 2 + 1] = v;
        }
        let track = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ));
        assert!(m.befehl(AudioBefehl::DeckLade(DeckId::A, track)).is_none());
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere(&mut m, 5_000);

        schicke(&mut m, AudioBefehl::DeckPause(DeckId::A));
        let _ = rendere(&mut m, 4_800);
        let stand = m.deck(DeckId::A).position();

        // Lange in der Ruhe stehen bleiben.
        let _ = rendere(&mut m, 48_000);
        assert_eq!(
            m.deck(DeckId::A).position(),
            stand,
            "ein ruhendes Deck darf seinen Zeiger nicht bewegen"
        );

        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere(&mut m, 100);
        let nachher = m.deck(DeckId::A).position();
        assert!(
            nachher >= stand && nachher <= stand + 110,
            "nach dem Wiederanlauf muss es dort weitergehen, wo es stand: {stand} -> {nachher}"
        );
    }

    /// Ein Sprung im Pausenzustand kommt an - die Abkuerzung verschluckt
    /// ihn nicht.
    ///
    /// Das ist der Cue-Fall: Wer bei stehendem Deck einen Hotcue drueckt,
    /// erwartet den Zeiger dort, auch wenn nichts zu hoeren ist.
    #[test]
    fn ein_sprung_im_pausenzustand_kommt_an() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.4, 480_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere(&mut m, 480);
        schicke(&mut m, AudioBefehl::DeckPause(DeckId::A));
        let _ = rendere(&mut m, 4_800);

        schicke(&mut m, AudioBefehl::DeckSuche(DeckId::A, 100_000));
        let _ = rendere(&mut m, 480);
        assert_eq!(
            m.deck(DeckId::A).position(),
            100_000,
            "der Sprung muss auch im Pausenzustand greifen"
        );
    }

    /// Ein Beat-Jump darf die Zeit zwischen Erzeugen und Abarbeiten seines
    /// Befehls nicht verlieren. Der Befehl wird hier bewusst vor weiteren
    /// Renderframes gebaut und erst danach im Callback ausgefuehrt.
    #[test]
    fn relativer_sprung_rechnet_erst_bei_verzoegerter_ausfuehrung() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.4, 480_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere(&mut m, 1_000);

        let befehl = AudioBefehl::DeckSpringeRelativ(DeckId::A, 4_800);
        let beim_erzeugen = m.deck(DeckId::A).position();
        let _ = rendere(&mut m, 2_000);
        let beim_abarbeiten = m.deck(DeckId::A).position();
        assert_eq!(
            beim_abarbeiten,
            beim_erzeugen + 2_000,
            "die simulierte Ring-Wartezeit muss das Deck weiterlaufen lassen"
        );

        schicke(&mut m, befehl);
        assert_eq!(
            m.deck(DeckId::A).position(),
            beim_abarbeiten + 4_800,
            "der Abstand muss von der Callback-Position statt vom alten Spiegel gelten"
        );
    }

    /// Der eingeschwungene Wert am Ende des Puffers.
    fn eingeschwungen(puffer: &[f32]) -> f32 {
        puffer[puffer.len() - 2]
    }

    /// Rendert blockweise mit Cue-Weg und gibt beide Blöcke zurück.
    ///
    /// Blockweise und nicht am Stück, aus demselben Grund wie bei
    /// [`rendere_blockweise`]: Die Cue-Glätter ziehen ihren Rampenschritt je
    /// Frame, aber `alles_ruht` und die Messung laufen je Block.
    fn rendere_cue(m: &mut Mixer, frames: usize, block: usize) -> (Vec<f32>, Vec<f32>) {
        let mut aus_alles = Vec::with_capacity(frames * KANAELE);
        let mut cue_alles = Vec::with_capacity(frames * 2);
        let mut puffer = vec![0.0f32; block * KANAELE];
        let mut cue = vec![0.0f32; block * 2];
        let mut fertig = 0;
        while fertig < frames {
            let jetzt = block.min(frames - fertig);
            let teil = &mut puffer[..jetzt * KANAELE];
            let cue_teil = &mut cue[..jetzt * 2];
            teil.fill(0.0);
            cue_teil.fill(0.0);
            m.rendere_mit_cue(teil, KANAELE, Some(cue_teil));
            aus_alles.extend_from_slice(teil);
            cue_alles.extend_from_slice(cue_teil);
            fertig += jetzt;
        }
        (aus_alles, cue_alles)
    }

    /// Ein Deck mit Gleichwert, Fader offen, Cue-Weg an, Kopfhörer auf 0 dB.
    ///
    /// Der Kopfhörerpegel wird ausdrücklich auf 1,0 gestellt und nicht bei
    /// seiner Vorgabe (−6 dB) gelassen: Ein Test, der die Vorgabe misst,
    /// misst zweimal dieselbe Konstante.
    ///
    /// Leise messen.
    fn ein_deck_mit_cue(pegel: f32) -> Mixer {
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(pegel, 200_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        schicke(&mut m, AudioBefehl::CueMix(0.0));
        m
    }

    /// Rendert blockweise mit Booth-Weg und gibt Summe und Booth zurueck.
    ///
    /// Wort fuer Wort wie [`rendere_cue`] darueber, nur mit dem dritten Bus statt dem
    /// zweiten.
    fn rendere_booth(m: &mut Mixer, frames: usize, block: usize) -> (Vec<f32>, Vec<f32>) {
        let mut aus_alles = Vec::with_capacity(frames * KANAELE);
        let mut booth_alles = Vec::with_capacity(frames * 2);
        let mut puffer = vec![0.0f32; block * KANAELE];
        let mut booth = vec![0.0f32; block * 2];
        let mut fertig = 0;
        while fertig < frames {
            let jetzt = block.min(frames - fertig);
            let teil = &mut puffer[..jetzt * KANAELE];
            let booth_teil = &mut booth[..jetzt * 2];
            teil.fill(0.0);
            booth_teil.fill(0.0);
            m.rendere_mit_bussen_ereignissen(teil, KANAELE, None, Some(booth_teil), None);
            aus_alles.extend_from_slice(teil);
            booth_alles.extend_from_slice(booth_teil);
            fertig += jetzt;
        }
        (aus_alles, booth_alles)
    }

    /// Ein Deck mit Gleichwert, Fader offen, Booth-Weg an.
    ///
    /// Leise messen, aus demselben Grund wie bei [`ein_deck_mit_cue`]:
    /// `soft_clip` biegt schon bei 0,5 um 3,7 %.
    fn ein_deck_mit_booth(pegel: f32) -> Mixer {
        let mut m = Mixer::neu(SR);
        m.booth_einschalten();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(pegel, 200_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        m
    }

    /// Der Booth ist vom Summenregler unabhaengig.
    ///
    /// Das ist die eine Zusicherung, auf der der dritte Bus steht: Der Summenregler ist
    /// der Saal, nicht die Kabine.
    ///
    /// Kontrolle im selben Test, und sie ist noetig: Die erste Zahl allein bewiese
    /// nur, dass ueberhaupt etwas ankommt.
    #[test]
    fn der_booth_haengt_nicht_am_summenregler() {
        let mut m = ein_deck_mit_booth(0.2);
        let (aus, booth) = rendere_booth(&mut m, 48_000, 480);
        let master_offen = eingeschwungen(&aus);
        let booth_offen = eingeschwungen(&booth);
        assert!(
            (master_offen - 0.2).abs() < 0.01,
            "bei offenem Summenregler muesste die Summe 0,2 sein, war {master_offen}"
        );
        assert!(
            (booth_offen - 0.2).abs() < 0.01,
            "der Booth muesste der Summe vor dem Summenregler entsprechen (0,2), war {booth_offen}"
        );

        // Summenregler ganz zu. Die Anlage verstummt, die Kabine nicht.
        schicke(&mut m, AudioBefehl::MasterGainDb(-60.0));
        let (aus, booth) = rendere_booth(&mut m, 48_000, 480);
        let master_zu = eingeschwungen(&aus);
        let booth_zu = eingeschwungen(&booth);
        assert!(
            master_zu.abs() < 0.001,
            "bei geschlossenem Summenregler muss die Anlage still sein, war {master_zu}"
        );
        assert!(
            (booth_zu - 0.2).abs() < 0.01,
            "der Booth muss unveraendert bei 0,2 bleiben, war {booth_zu}"
        );
    }

    /// Der Booth-Pegel wirkt — und nur auf den Booth.
    ///
    /// Gemessen wird gegen einen Wert, der sich unterscheiden kann: nicht
    /// gegen die Vorgabe (0 dB), sondern gegen −12,0 dB. Ein Test gegen die
    /// Vorgabe misst zweimal dieselbe Konstante.
    #[test]
    fn der_booth_pegel_wirkt_und_nur_auf_den_booth() {
        let mut m = ein_deck_mit_booth(0.2);
        let (_, booth) = rendere_booth(&mut m, 48_000, 480);
        let voll = eingeschwungen(&booth);

        schicke(&mut m, AudioBefehl::BoothPegel(db_zu_linear(-12.0)));
        let (aus, booth) = rendere_booth(&mut m, 48_000, 480);
        let leiser = eingeschwungen(&booth);
        let master = eingeschwungen(&aus);

        let fall_db = 20.0 * (voll / leiser).log10();
        assert!(
            (fall_db - 12.0).abs() < 0.2,
            "−12 dB am Booth muessten 12 dB Fall sein, gemessen {fall_db} ({voll} -> {leiser})"
        );
        assert!(
            (master - 0.2).abs() < 0.01,
            "der Summenregler darf davon nichts merken, war {master}"
        );
    }

    /// Ohne Booth-Weg wird der Pegel gesetzt statt gerampt.
    ///
    /// Dieselbe Falle wie bei den zwei Cue-Glaettern und beim Trim: Der Frame-Loop
    /// ruehrt den Booth-Glaetter nur bei `booth_aktiv` an. Eine Rampe, die nie einen
    /// Schritt bekommt, haelt `alles_ruht` fuer immer auf `false`.
    #[test]
    fn ohne_booth_weg_rampt_der_booth_pegel_nicht() {
        let mut ohne = Mixer::neu(SR);
        assert!(ohne.alles_ruht(), "ein frischer Mixer ruht");
        schicke(&mut ohne, AudioBefehl::BoothPegel(db_zu_linear(-20.0)));
        assert!(
            ohne.alles_ruht(),
            "ohne Booth-Weg darf der Pegel keine Rampe starten"
        );

        let mut mit = Mixer::neu(SR);
        mit.booth_einschalten();
        assert!(mit.alles_ruht(), "auch mit Weg ruht er erst einmal");
        schicke(&mut mit, AudioBefehl::BoothPegel(db_zu_linear(-20.0)));
        assert!(
            !mit.alles_ruht(),
            "eine laufende Booth-Rampe ist keine Ruhe"
        );
    }

    /// Der Cue greift vor dem Fader ab.
    ///
    /// Das ist die eine Zusicherung, auf der PFL steht. Genau das ist Vorhören.
    #[test]
    fn der_cue_greift_vor_dem_fader_ab() {
        let mut m = ein_deck_mit_cue(0.2);
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        let (aus, cue) = rendere_cue(&mut m, 48_000, 480);
        let master_offen = eingeschwungen(&aus);
        let cue_offen = eingeschwungen(&cue);
        assert!(
            (master_offen - 0.2).abs() < 0.01,
            "bei offenem Fader müsste die Summe 0,2 sein, war {master_offen}"
        );
        assert!(
            (cue_offen - 0.2).abs() < 0.01,
            "der Cue müsste dem Kanal vor dem Fader entsprechen (0,2), war {cue_offen}"
        );

        // Fader ganz zu. Die Anlage verstummt, der Kopfhörer nicht.
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, -60.0));
        let (aus, cue) = rendere_cue(&mut m, 48_000, 480);
        let master_zu = eingeschwungen(&aus);
        let cue_zu = eingeschwungen(&cue);
        assert!(
            master_zu.abs() < 0.002,
            "bei zugezogenem Fader müsste die Summe still sein, war {master_zu}"
        );
        assert!(
            (cue_zu - 0.2).abs() < 0.01,
            "der Cue darf sich vom Fader NICHT ändern, war {cue_zu} statt {cue_offen}"
        );

        // Kontrolle: PFL aus, und der Cue ist still.
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, false));
        let (_, cue) = rendere_cue(&mut m, 48_000, 480);
        let cue_ohne = eingeschwungen(&cue);
        assert!(
            cue_ohne.abs() < 0.002,
            "Kontrolle: ohne PFL muss der Cue still sein, war {cue_ohne}"
        );
    }

    /// Der PFL-Schalter ändert am Ton der Anlage keine Zeile — bitgenau.
    ///
    /// Der Abgriff ist parallel. Wäre er es nicht, stünde hier eine
    /// Abweichung, und niemand hätte sie im Kopfhörer gehört.
    #[test]
    fn pfl_aendert_die_summe_nicht() {
        let mut ohne = ein_deck_mit_cue(0.2);
        let mut mit = ein_deck_mit_cue(0.2);
        schicke(&mut mit, AudioBefehl::Pfl(DeckId::A, true));
        let (aus_ohne, _) = rendere_cue(&mut ohne, 4_800, 480);
        let (aus_mit, cue_mit) = rendere_cue(&mut mit, 4_800, 480);
        assert_eq!(
            aus_ohne, aus_mit,
            "PFL darf die Summe nicht um ein Bit verändern"
        );
        // Kontrolle: Der Cue hat sehr wohl etwas bekommen.
        assert!(
            spitze(&cue_mit) > 0.1,
            "Kontrolle: im Cue müsste Signal stehen, war {}",
            spitze(&cue_mit)
        );
    }

    /// Cue/Master ganz rechts ist der Master — Sample für Sample.
    #[test]
    fn cue_mix_ganz_rechts_ist_der_master() {
        let mut m = ein_deck_mit_cue(0.2);
        schicke(&mut m, AudioBefehl::CueMix(1.0));
        // PFL ausdrücklich AN: Bei `mix = 1` darf der Cue-Anteil trotzdem
        // nicht durchkommen. Ohne diese Zeile prüfte der Test die stille
        // Hälfte.
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        let (aus, cue) = rendere_cue(&mut m, 48_000, 480);
        // Nur der eingeschwungene Teil: Die Mix-Rampe braucht ihre 10 ms.
        let ab = aus.len() / 2;
        let mut groesste = 0.0f32;
        for i in (ab..aus.len()).step_by(2) {
            groesste = groesste.max((aus[i] - cue[i]).abs());
        }
        assert!(
            groesste < 1e-6,
            "bei Cue/Master = 1 muss der Cue der Master sein, grösste Abweichung {groesste:e}"
        );
        assert!(
            eingeschwungen(&cue) > 0.15,
            "Kontrolle: es muss überhaupt Signal geflossen sein, war {}",
            eingeschwungen(&cue)
        );
    }

    /// Ein Klangformer je parallelem Ausgang: Cue-Master und Booth erhalten
    /// ihre ungeformten Abgriffe und stimmen bei gleichen Gains mit Master
    /// überein. Die niedrige Testamplitude erkennt auch doppeltes Clipping,
    /// das ein bereits voll abgeschnittener Testton verdecken würde.
    #[test]
    fn master_ausgang_faerbt_cue_und_booth_genau_einmal() {
        use super::super::master::Mastermodus;
        for modus in [
            Mastermodus::Transparent,
            Mastermodus::Saturator,
            Mastermodus::Clipper,
        ] {
            let mut m = ein_deck_mit_cue(0.08);
            m.booth_einschalten();
            schicke(&mut m, AudioBefehl::CueMix(1.0));
            schicke(&mut m, AudioBefehl::BoothPegel(1.0));
            schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
            schicke(
                &mut m,
                AudioBefehl::MasterAusgang(
                    modus,
                    2.0,
                    super::super::master::Masterqualitaet::Standard,
                ),
            );
            let mut master = [0.0; 960];
            let mut cue = [0.0; 960];
            let mut booth = [0.0; 960];
            for block in 0..100 {
                m.rendere_mit_bussen_ereignissen(
                    &mut master,
                    2,
                    Some(&mut cue),
                    Some(&mut booth),
                    None,
                );
                if block > 50 {
                    for i in 0..master.len() {
                        assert!((master[i] - cue[i]).abs() < 1e-6, "Cue, {modus:?}");
                        assert!((master[i] - booth[i]).abs() < 1e-6, "Booth, {modus:?}");
                    }
                }
            }
            assert!(spitze(&master) > 0.07);
            // Der Booth bleibt auch in diesem Klangmodus vor dem Masterfader.
            schicke(&mut m, AudioBefehl::MasterGainDb(-60.0));
            for _ in 0..100 {
                m.rendere_mit_bussen_ereignissen(
                    &mut master,
                    2,
                    Some(&mut cue),
                    Some(&mut booth),
                    None,
                );
            }
            assert!(spitze(&master) < 0.001);
            assert!(spitze(&booth) > 0.07);
        }
    }

    /// Der Kopfhörerpegel dämpft um genau den bestellten Betrag.
    #[test]
    fn masterqualitaet_erreicht_master_cue_und_booth_im_selben_befehl() {
        use super::super::master::{Mastermodus, Masterqualitaet};

        let mut m = ein_deck_mit_cue(0.08);
        m.booth_einschalten();
        schicke(
            &mut m,
            AudioBefehl::MasterAusgang(Mastermodus::Clipper, 3.0, Masterqualitaet::Oversampled4x),
        );

        assert_eq!(
            m.master_kette.ausgangsqualitaet(),
            Masterqualitaet::Oversampled4x
        );
        assert_eq!(m.cue_ausgang.qualitaet(), Masterqualitaet::Oversampled4x);
        assert_eq!(m.booth_ausgang.qualitaet(), Masterqualitaet::Oversampled4x);
        assert!(!m.master_kette.ausgangsqualitaet_wechselt());
        assert!(!m.cue_ausgang.qualitaetswechsel_laeuft());
        assert!(!m.booth_ausgang.qualitaetswechsel_laeuft());
    }

    #[test]
    fn der_kopfhoererpegel_daempft() {
        // 0,05 statt 0,2: Hier wird ein Verhältnis gemessen, und der
        // Soft-Clip verzerrt jedes Verhältnis ein wenig. Bei 0,05 liegt
        // sein Beitrag unter 0,05 %, also weit unter der Schranke.
        let mut m = ein_deck_mit_cue(0.05);
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        let (_, cue) = rendere_cue(&mut m, 48_000, 480);
        let voll = eingeschwungen(&cue);

        schicke(&mut m, AudioBefehl::CuePegel(db_zu_linear(-6.0)));
        let (aus, cue) = rendere_cue(&mut m, 48_000, 480);
        let gedaempft = eingeschwungen(&cue);
        let db = 20.0 * (gedaempft / voll).log10();
        assert!(
            (db + 6.0).abs() < 0.1,
            "−6 dB am Kopfhörer ergaben {db:.3} dB (voll {voll}, gedämpft {gedaempft})"
        );
        assert!(
            (0.501 - gedaempft / voll).abs() < 0.01,
            "der Faktor müsste 0,501 sein, war {}",
            gedaempft / voll
        );
        assert!(
            (eingeschwungen(&aus) - 0.05).abs() < 0.005,
            "der Kopfhörerpegel darf die Summe nicht anfassen, war {}",
            eingeschwungen(&aus)
        );
    }

    /// Zwei gedrückte PFL-Tasten summieren sich — ohne Normierung.
    ///
    /// Ein Teiler durch die Zahl der aktiven Schalter liesse die Lautstärke im
    /// Kopfhörer beim Dazuschalten springen. Kein Pult tut das.
    #[test]
    fn zwei_pfl_kanaele_summieren_sich() {
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        zwei_decks_lang(&mut m, 0.1, 200_000);
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        schicke(&mut m, AudioBefehl::CueMix(0.0));
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        let (_, cue) = rendere_cue(&mut m, 48_000, 480);
        let einer = eingeschwungen(&cue);
        schicke(&mut m, AudioBefehl::Pfl(DeckId::B, true));
        let (_, cue) = rendere_cue(&mut m, 48_000, 480);
        let beide = eingeschwungen(&cue);
        assert!(
            (einer - 0.1).abs() < 0.01,
            "ein PFL-Kanal müsste 0,1 ergeben, war {einer}"
        );
        assert!(
            (beide - 0.2).abs() < 0.01,
            "zwei PFL-Kanäle müssten sich zu 0,2 addieren, waren {beide}"
        );
    }

    /// Ohne Cue-Weg wird nichts gerechnet — und nichts bleibt hängen.
    ///
    /// Zwei Aussagen in einem Test, weil sie dieselbe Ursache haben: Der Frame-Loop
    /// rührt die Cue-Glätter nur bei `cue_aktiv` an. Also müssen die Befehle ohne
    /// Cue-Weg sofort wirken statt zu rampen.
    #[test]
    fn ohne_cue_weg_rampen_die_cue_regler_nicht() {
        let mut ohne = Mixer::neu(SR);
        schicke(&mut ohne, AudioBefehl::CueMix(1.0));
        assert_eq!(
            ohne.cue_mix.wert(),
            1.0,
            "ohne Cue-Weg muss der Wert sofort stehen"
        );
        assert!(
            ohne.cue_mix.ruht(),
            "ohne Cue-Weg darf keine Rampe laufen — sonst schläft der Mixer nie wieder ein"
        );
        assert!(
            ohne.alles_ruht(),
            "ein Mixer ohne Quelle muss nach einem Cue-Befehl weiter ruhen"
        );

        // Kontrolle: MIT Cue-Weg wird gerampt, sonst knackte es im Ohr.
        let mut mit = Mixer::neu(SR);
        mit.cue_einschalten();
        schicke(&mut mit, AudioBefehl::CueMix(1.0));
        assert!(
            mit.cue_mix.wert() < 0.5,
            "mit Cue-Weg muss der Regler rampen, stand aber schon bei {}",
            mit.cue_mix.wert()
        );
        assert!(!mit.alles_ruht(), "eine laufende Cue-Rampe ist keine Ruhe");
    }

    /// Ohne Cue-Weg bleibt der Cue-Block still, auch mit gedrücktem PFL —
    /// und ein zu kurzer Block bringt den Callback nicht um.
    ///
    /// Zwei verschiedene Zusagen, deshalb zwei Fälle: Ohne Cue-Weg wird gar nicht
    /// gerechnet, der Block bleibt still. Mit zu kurzem Block wird gerechnet (die
    /// Rampen müssen laufen, siehe
    /// `ein_zu_kurzer_cue_puffer_haelt_die_rampen_nicht_an`) und geschrieben, so weit
    /// der Platz reicht — nur eben ohne Panic, denn ein Panic im Callback ist Stille.
    #[test]
    fn ein_stummer_cue_block_bleibt_still_ein_kurzer_ueberlebt() {
        for (name, aktiv, cue_len) in [
            ("ohne Cue-Weg", false, 480 * 2),
            ("zu kurzer Block", true, 100 * 2),
        ] {
            let mut m = Mixer::neu(SR);
            if aktiv {
                m.cue_einschalten();
            }
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 200_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
            schicke(&mut m, AudioBefehl::CuePegel(1.0));

            let mut aus = vec![0.0f32; 480 * KANAELE];
            let mut cue = vec![0.123f32; cue_len];
            m.rendere_mit_cue(&mut aus, KANAELE, Some(&mut cue));

            if aktiv {
                assert!(
                    spitze(&cue) > 0.0,
                    "{name}: so weit der Platz reicht, muss geschrieben werden"
                );
            } else {
                assert!(
                    cue.iter().all(|s| *s == 0.0),
                    "{name}: ohne Cue-Weg muss der Block genullt sein"
                );
            }
            // Kontrolle: Die Anlage hat trotzdem gespielt. Die Schranke
            // ist niedrig, weil das ein Block von 480 Frames ist — der
            // Kanalfader rampt in dieser Zeit gerade erst von −6 dB auf 0.
            assert!(
                spitze(&aus) > 0.2,
                "{name}: Kontrolle — die Summe müsste klingen, war {}",
                spitze(&aus)
            );
        }
    }

    /// Ein zu kurzer Cue-Puffer hält die Rampen nicht an.
    ///
    /// `alles_ruht` kennt nur `cue_aktiv`. Hinge das Rechnen zusätzlich an der
    /// Puffergrösse, stünde eine Rampe still, während `alles_ruht` sie für laufend hält
    /// — der Mixer schliefe nie wieder ein, und beim nächsten Ton spränge der
    /// Kopfhörerpegel.
    #[test]
    fn ein_zu_kurzer_cue_puffer_haelt_die_rampen_nicht_an() {
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        // Eine Quelle, damit `alles_ruht` nicht ohnehin abkürzt.
        schicke(&mut m, AudioBefehl::TestTon(true));
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        assert!(!m.cue_pegel.ruht(), "die Rampe muss laufen");

        // Absichtlich zu kurz: 480 Frames gefragt, Platz für 100.
        let mut aus = vec![0.0f32; 480 * KANAELE];
        let mut cue = vec![0.0f32; 100 * 2];
        for _ in 0..40 {
            m.rendere_mit_cue(&mut aus, KANAELE, Some(&mut cue));
        }
        assert!(
            m.cue_pegel.ruht(),
            "nach 400 ms muss die Rampe am Ziel sein, stand aber bei {}",
            m.cue_pegel.wert()
        );
        assert!(
            (m.cue_pegel.wert() - 1.0).abs() < 1e-3,
            "und zwar beim bestellten Wert, war {}",
            m.cue_pegel.wert()
        );
    }

    /// NaN und Unendlich kommen nicht in die Rampe.
    ///
    /// `f32::clamp` und `f32::max` lassen NaN durch. Ein NaN als Rampenziel
    /// bliebe für immer stehen und hielte `alles_ruht` auf `false`.
    #[test]
    fn nan_und_unendlich_kommen_nicht_in_die_cue_regler() {
        for schlecht in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            let mut m = Mixer::neu(SR);
            m.cue_einschalten();
            schicke(&mut m, AudioBefehl::CueMix(schlecht));
            schicke(&mut m, AudioBefehl::CuePegel(schlecht));
            assert!(
                m.cue_mix.wert().is_finite() && m.cue_pegel.wert().is_finite(),
                "{schlecht} ist durchgekommen: mix {}, pegel {}",
                m.cue_mix.wert(),
                m.cue_pegel.wert()
            );
            // Und der Mixer schläft weiter ein — das ist die Folge, um die
            // es geht.
            let mut aus = vec![0.0f32; 480 * KANAELE];
            let mut cue = vec![0.0f32; 480 * 2];
            for _ in 0..40 {
                m.rendere_mit_cue(&mut aus, KANAELE, Some(&mut cue));
            }
            assert!(
                m.alles_ruht(),
                "nach {schlecht} muss der Mixer wieder einschlafen können"
            );
        }
    }

    /// Deck A spielt einen konstanten Pegel auf einem Kanal — der gemeinsame
    /// Ausgangspunkt der vier Tests unten für `MasterGainDb`, `DeckGainDb`,
    /// `DeckTrimDb` und `DeckEqGain`.
    fn deck_a_spielt() -> Mixer {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 400_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        m
    }

    /// Schickt einen gültigen Wert über `gueltig`, lässt ihn eine Sekunde
    /// einschwingen (50 Zeitkonstanten — keine der vier betroffenen Rampen
    /// ist länger als `TAU_MASTER_MS`), schickt bei `boese` zusätzlich NaN,
    /// +unendlich und −unendlich hinterher und rendert dann `frames` Frames.
    fn probiere(
        gueltig: impl Fn(f32) -> AudioBefehl,
        wert: f32,
        boese: bool,
        frames: usize,
    ) -> Vec<f32> {
        let mut m = deck_a_spielt();
        schicke(&mut m, gueltig(wert));
        let _ = rendere_blockweise(&mut m, SR as usize, 480);
        if boese {
            for schlecht in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
                schicke(&mut m, gueltig(schlecht));
            }
        }
        rendere_blockweise(&mut m, frames, 480)
    }

    /// NaN, +unendlich und −unendlich im Summenregler verwerfen statt den Zustand zu
    /// vergiften.
    #[test]
    fn nan_im_master_gain_laesst_den_zustand_stehen() {
        let referenz = probiere(AudioBefehl::MasterGainDb, -6.0, false, 480);
        let mit_boesen = probiere(AudioBefehl::MasterGainDb, -6.0, true, 480);
        assert!(
            mit_boesen.iter().all(|s| s.is_finite()),
            "NaN/unendlich dürfen den Ausgang nicht vergiften"
        );
        assert_eq!(
            mit_boesen, referenz,
            "NaN und +-unendlich müssen den Summenregler unverändert lassen"
        );
        // Kontrolle: ein zweiter gültiger Wert ändert den Ausgang wirklich —
        // sonst mäße dieser Test gar nichts.
        let anders = probiere(AudioBefehl::MasterGainDb, -20.0, false, 480);
        assert_ne!(
            referenz, anders,
            "ein anderer gültiger Wert muss den Ausgang ändern"
        );
    }

    /// Wie oben, für `DeckGainDb` — den Kanalfader.
    #[test]
    fn nan_im_deck_gain_laesst_den_zustand_stehen() {
        let gueltig = |db| AudioBefehl::DeckGainDb(DeckId::A, db);
        let referenz = probiere(gueltig, -6.0, false, 480);
        let mit_boesen = probiere(gueltig, -6.0, true, 480);
        assert!(
            mit_boesen.iter().all(|s| s.is_finite()),
            "NaN/unendlich dürfen den Ausgang nicht vergiften"
        );
        assert_eq!(
            mit_boesen, referenz,
            "NaN und +-unendlich müssen den Kanalfader unverändert lassen"
        );
        let anders = probiere(gueltig, -20.0, false, 480);
        assert_ne!(
            referenz, anders,
            "ein anderer gültiger Wert muss den Ausgang ändern"
        );
    }

    /// Wie oben, für `DeckTrimDb`.
    #[test]
    fn nan_im_trim_laesst_den_zustand_stehen() {
        let gueltig = |db| AudioBefehl::DeckTrimDb(DeckId::A, db);
        let referenz = probiere(gueltig, 6.0, false, 480);
        let mit_boesen = probiere(gueltig, 6.0, true, 480);
        assert!(
            mit_boesen.iter().all(|s| s.is_finite()),
            "NaN/unendlich dürfen den Ausgang nicht vergiften"
        );
        assert_eq!(
            mit_boesen, referenz,
            "NaN und +-unendlich müssen den Trim unverändert lassen"
        );
        let anders = probiere(gueltig, -6.0, false, 480);
        assert_ne!(
            referenz, anders,
            "ein anderer gültiger Wert muss den Ausgang ändern"
        );
    }

    /// Wie oben, für `DeckEqGain` — geprüft am Tief-Band, das den
    /// Gleichwert (konstant, also praktisch Gleichspannung) durchlässt.
    #[test]
    fn nan_im_eq_gain_laesst_den_zustand_stehen() {
        let gueltig = |g| AudioBefehl::DeckEqGain(DeckId::A, Band::Tief, g);
        let referenz = probiere(gueltig, 2.0, false, 480);
        let mit_boesen = probiere(gueltig, 2.0, true, 480);
        assert!(
            mit_boesen.iter().all(|s| s.is_finite()),
            "NaN/unendlich dürfen den Ausgang nicht vergiften"
        );
        assert_eq!(
            mit_boesen, referenz,
            "NaN und +-unendlich müssen das EQ-Band unverändert lassen"
        );
        let anders = probiere(gueltig, 0.25, false, 480);
        assert_ne!(
            referenz, anders,
            "ein anderer gültiger Wert muss den Ausgang ändern"
        );
    }

    /// Der Cue hat eine eigene Pegelanzeige, und sie misst vor der Grenze.
    #[test]
    fn der_cue_wird_gemessen() {
        let mut m = ein_deck_mit_cue(0.2);
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        rendere_cue(&mut m, 48_000, 480);
        // Gefragt wird die gehaltene Spitze und nicht die momentane:
        // `Pegelmesser::spitze` fällt mit der Zeit ab, und gelesen wird nach dem letzten
        // Block.
        //
        // Auf die gehaltene Spitze darf die Schranke eng sein: Gemessen wird
        // vor der Begrenzung, also ohne den Beitrag des Soft-Clips.
        assert!(
            (m.cue_pegel().gehalten() - 0.2).abs() < 0.002,
            "die Cue-Anzeige müsste 0,2 zeigen, war {}",
            m.cue_pegel().gehalten()
        );
        assert!(
            m.master_pegel().spitze() > 0.15,
            "Kontrolle: der Master misst weiter, war {}",
            m.master_pegel().spitze()
        );

        // Zwei laute PFL-Kanäle übersteuern den Cue-Bus, und die gehaltene
        // Spitze muss das zeigen — gemessen wird vor der Klemmung.
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        zwei_decks_lang(&mut m, 0.9, 200_000);
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        schicke(&mut m, AudioBefehl::Pfl(DeckId::B, true));
        let (_, cue) = rendere_cue(&mut m, 48_000, 480);
        assert!(
            spitze(&cue) <= 1.0,
            "der Cue-Ausgang darf nie über Vollpegel gehen, war {}",
            spitze(&cue)
        );
        assert!(
            m.cue_pegel().gehalten() > 1.0,
            "die gehaltene Cue-Spitze müsste über 1 liegen, war {}",
            m.cue_pegel().gehalten()
        );
    }

    #[test]
    fn ist_still_bevor_etwas_eingeschaltet_wird() {
        let mut m = Mixer::neu(SR);
        let puffer = rendere(&mut m, 4096);
        assert!(
            puffer.iter().all(|s| *s == 0.0),
            "vor dem Einschalten muss es exakt still sein"
        );
    }

    #[test]
    fn crossfader_mitte_laesst_beide_decks_durch() {
        // Additiv: in der Mitte stehen beide auf 1,0 — kein Loch.
        let mut m = Mixer::neu(SR);
        zwei_decks(&mut m, 0.25);
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
        let puffer = rendere(&mut m, 48_000);
        let wert = eingeschwungen(&puffer);
        assert!(
            (wert - 0.5).abs() < 0.02,
            "zwei Decks à 0,25 sollten 0,5 ergeben, waren {wert}"
        );
    }

    #[test]
    fn crossfader_ganz_links_schaltet_deck_b_ab() {
        let mut m = Mixer::neu(SR);
        zwei_decks(&mut m, 0.25);
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        let puffer = rendere(&mut m, 48_000);
        let wert = eingeschwungen(&puffer);
        assert!(
            (wert - 0.25).abs() < 0.02,
            "nur Deck A sollte 0,25 ergeben, waren {wert}"
        );
    }

    #[test]
    fn crossfader_ueberblendet_ohne_knack() {
        let mut m = Mixer::neu(SR);
        // Der Track muss länger sein als alles, was hier gerendert wird. Sonst misst der
        // Test das harte Track-Ende statt den Crossfader.
        zwei_decks_lang(&mut m, 0.3, 200_000);
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        rendere(&mut m, 48_000);
        // Harter Sprung von ganz links nach ganz rechts.
        schicke(&mut m, AudioBefehl::Crossfader { a: 0.0, b: 1.0 });
        let puffer = rendere(&mut m, 48_000);
        let links: Vec<f32> = puffer
            .as_chunks::<KANAELE>()
            .0
            .iter()
            .map(|f| f[0])
            .collect();
        let (wo, groesster) = links
            .windows(2)
            .enumerate()
            .map(|(i, w)| (i, (w[1] - w[0]).abs()))
            .fold((0usize, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
        // Bei Gleichwert-Tracks ist jeder Sprung ein Knack. Die Rampe von 2 ms
        // verteilt den Wechsel auf rund 96 Samples.
        assert!(
            groesster < 0.02,
            "Crossfader knackt: Sprung {groesster} bei Sample {wo}              (davor {:?}, danach {:?})",
            &links[wo.saturating_sub(3)..=wo],
            &links[wo + 1..(wo + 4).min(links.len())]
        );
    }

    #[test]
    fn master_regelt_die_summe() {
        let mut m = Mixer::neu(SR);
        zwei_decks(&mut m, 0.25);
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
        schicke(&mut m, AudioBefehl::MasterGainDb(-6.0));
        let puffer = rendere(&mut m, 48_000);
        let wert = eingeschwungen(&puffer);
        // 0,5 mal 10^(-6/20) = 0,5 * 0,5012 = 0,2506
        assert!(
            (wert - 0.2506).abs() < 0.02,
            "Master −6 dB sollte 0,25 ergeben, waren {wert}"
        );
    }

    /// Der Trim hebt den Kanal, und zwar um genau so viel, wie draufsteht.
    ///
    /// Gemessen wird der Effektivwert und nicht ein einzelner Abtastwert:
    /// Ein Wert am Pufferende sagt nichts darüber, ob die Rampe unterwegs
    /// gesprungen ist. Die ersten 50 ms fallen weg — dort läuft der Glätter
    /// noch, und ein τ von 10 ms ist nach 50 ms auf 0,7 % Rest herunter.
    #[test]
    fn trim_hebt_den_pegel() {
        const PEGEL: f32 = 0.05;
        // 50 ms bei 48 kHz.
        const EINSCHWINGEN: usize = 2_400;

        /// Effektivwert des linken Kanals, ohne die Einschwingzeit.
        fn effektivwert(puffer: &[f32]) -> f64 {
            let links: Vec<f64> = puffer
                .as_chunks::<KANAELE>()
                .0
                .iter()
                .skip(EINSCHWINGEN)
                .map(|f| f64::from(f[0]))
                .collect();
            assert!(
                !links.is_empty(),
                "nach dem Einschwingen blieb nichts übrig"
            );
            (links.iter().map(|s| s * s).sum::<f64>() / links.len() as f64).sqrt()
        }

        // Ein Kanal, damit hier der Trim gemessen wird und nicht die Summe. `None` heisst:
        // gar kein Trim-Befehl.
        let messe = |trim_db: Option<f32>| -> f64 {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(PEGEL, 200_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            if let Some(db) = trim_db {
                schicke(&mut m, AudioBefehl::DeckTrimDb(DeckId::A, db));
            }
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            effektivwert(&rendere_blockweise(&mut m, 48_000, 480))
        };

        let ohne = messe(None);
        assert!(ohne > 0.001, "ohne Trim kam gar kein Signal an: {ohne}");

        // Null Dezibel ist der Faktor 1,0 — der Regler darf nichts tun.
        let bei_null = messe(Some(0.0));
        let unterschied_db = 20.0 * (bei_null / ohne).log10();
        assert!(
            unterschied_db.abs() < 0.05,
            "Trim 0 dB hat den Pegel verstellt: {unterschied_db:.3} dB \
             (ohne {ohne:.6}, mit {bei_null:.6})"
        );

        let bei_plus6 = messe(Some(6.0));
        let hub_db = 20.0 * (bei_plus6 / ohne).log10();
        assert!(
            (hub_db - 6.0).abs() < 0.2,
            "Trim +6 dB hob um {hub_db:.3} dB statt um 6,0 \
             (ohne {ohne:.6}, mit {bei_plus6:.6})"
        );
    }

    #[test]
    fn zwei_laute_decks_werden_begrenzt_nicht_verzerrt_ueber_eins() {
        // Der DJ-Normalfall: zwei gleichlaute Decks summieren sich auf bis zu +6 dB. Der
        // Ausgang darf trotzdem nie über 1,0 gehen.
        let mut m = Mixer::neu(SR);
        zwei_decks(&mut m, 0.9);
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
        let puffer = rendere(&mut m, 48_000);
        assert!(
            spitze(&puffer) <= 1.0,
            "Ausgang über Vollpegel: {}",
            spitze(&puffer)
        );
        // Und die Anzeige muss die Übersteuerung sichtbar machen.
        assert!(
            m.master_pegel().gehalten() > 1.0,
            "gehaltene Spitze müsste über 1 liegen, war {}",
            m.master_pegel().gehalten()
        );
    }

    #[test]
    fn pegelanzeige_trennt_die_decks() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 48_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        rendere(&mut m, 48_000);

        assert!(
            m.deck_pegel(DeckId::A).spitze() > 0.4,
            "Deck A müsste Ausschlag zeigen, war {}",
            m.deck_pegel(DeckId::A).spitze()
        );
        assert!(
            m.deck_pegel(DeckId::B).spitze() < 0.001,
            "Deck B ist leer und müsste bei null stehen, war {}",
            m.deck_pegel(DeckId::B).spitze()
        );
    }

    /// Der Kanalfader hinter dem Filter klingt wie derselbe Fader davor.
    ///
    /// Nicht bitgenau, sondern < 1e-5 je Sample.
    #[test]
    fn fader_hinter_dem_filter_klingt_wie_davor() {
        let g = db_zu_linear(-20.0);
        // Ein Filter, der wirklich arbeitet: Tiefpass halb zugedreht, Güte 2.
        let (stellung, guete) = (-0.5, 2.0);
        let (mut iso_a, mut iso_b) = (Isolator::neu(SR), Isolator::neu(SR));
        let (mut sweep_a, mut sweep_b) = (Sweep::neu(SR), Sweep::neu(SR));
        sweep_a.stelle(stellung, guete);
        sweep_b.stelle(stellung, guete);

        let mut groesste_abweichung = 0.0f32;
        let mut groesste_wirkung = 0.0f32;
        for i in 0..24_000 {
            let t = i as f32 / SR;
            // Zwei Töne weit auseinander, damit alle drei Bänder etwas zu
            // tun bekommen und der Sweep hörbar eingreift.
            let x = ((std::f32::consts::TAU * 1000.0 * t).sin()
                + (std::f32::consts::TAU * 80.0 * t).sin() * 0.5)
                * 0.4;

            // Kette A: Gain vor dem Filter.
            let a = iso_a.schritt(x * g, 1.4, 0.6, 1.0);
            let (a, _) = sweep_a.schritt(a, a);

            // Kette B: Gain hinter dem Filter, wie im Mixer.
            let b = iso_b.schritt(x, 1.4, 0.6, 1.0);
            let (b, _) = sweep_b.schritt(b, b);
            let b_gefiltert = b;
            let b = b * g;

            groesste_abweichung = groesste_abweichung.max((a - b).abs());
            groesste_wirkung = groesste_wirkung.max((b_gefiltert - x).abs());
        }

        assert!(
            groesste_wirkung > 0.05,
            "Kontrolle: Isolator und Filter verbiegen das Signal gar nicht \
             (grösste Wirkung {groesste_wirkung:e}) — dann bewiese der Test nichts"
        );
        assert!(
            groesste_abweichung < 1e-5,
            "Gain vor und hinter dem Filter weichen um {groesste_abweichung:e} ab, \
             erlaubt ist 1e-5"
        );
    }

    /// Bei Fader 0 dB und neutralen Reglern ist der Ausgang des Mixers die Quelle durch Soft-Clip und
    /// Klemme — Bit für Bit.
    ///
    /// Gerendert wird derselbe Ablauf: ein Kanal, ein Sinus von 1000 Hz mit Amplitude 0,5,
    /// `setDeckGain` auf 0 dB, eine halbe Sekunde blockweise wie die Soundkarte.
    ///
    /// Warum das bitgenau sein darf: Der Fader steht auf 0 dB, und `db_zu_linear(0.0)` ist exakt
    /// 1,0.
    #[test]
    fn bei_null_db_klingt_es_wie_vor_der_verlegung() {
        use crate::audio::dsp::{klemme, soft_clip};

        let frames = 48_000usize;
        let quelle =
            |i: usize| (std::f32::consts::TAU * 1000.0 * (i as f32) / 48_000.0).sin() * 0.5;
        // Das Orakel: die Quelle durch die Endstufe des Legacy-Modus (Limiter aus: bitgleich).
        let soll = |i: usize| klemme(soft_clip(quelle(i)));
        let mut daten = vec![0.0f32; frames * 2];
        for (i, paar) in daten.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let s = quelle(i);
            paar[0] = s;
            paar[1] = s;
        }
        let track = Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ));

        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(m.befehl(AudioBefehl::DeckLade(DeckId::A, track)).is_none());
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let puffer = rendere_blockweise(&mut m, 24_000, 480);

        for k in 0..8 {
            let ist = puffer[(20_000 + k) * KANAELE];
            let erwartet = soll(20_000 + k);
            assert_eq!(
                ist.to_bits(),
                erwartet.to_bits(),
                "Sample {} weicht ab: {ist} ({:#010x}) statt {erwartet} ({:#010x})",
                20_000 + k,
                ist.to_bits(),
                erwartet.to_bits()
            );
        }
        // Die Spitze ab Sample 1000 (davor hebt die Hüllkurve des Decks an).
        let erwartete_spitze = (1_000..24_000)
            .map(|i| soll(i).abs())
            .fold(0.0f32, f32::max);
        assert_eq!(
            spitze(&puffer).to_bits(),
            erwartete_spitze.to_bits(),
            "die Spitze weicht ab: {} statt {erwartete_spitze}",
            spitze(&puffer)
        );
    }

    /// Zwei Abgriffe je Kanal: vor und hinter dem Fader.
    ///
    /// Der Fader auf −20 dB gezogen: Der Wert vor ihm bleibt stehen, der hinter ihm
    /// fällt um genau zwanzig Dezibel.
    ///
    /// Kontrolle zuerst: Bei Fader 0 dB müssen beide Werte gleich sein.
    #[test]
    fn die_kanalanzeige_misst_vor_und_hinter_dem_fader() {
        /// Der Abstand zweier linearer Pegel in Dezibel.
        fn abstand_db(a: f32, b: f32) -> f32 {
            20.0 * (a / b).log10()
        }

        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.25, 400_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));

        // Gelesen wird die gehaltene Spitze eines frischen Fensters, nicht die angezeigte. Die
        // Anzeige fällt je Block um einen Block Abfall (−0,29 dB), wenn die Blockspitze nicht
        // größer ist als der angezeigte Wert (`Pegelmesser::block`, `>` statt `>=`) — bei einem
        // exakt konstanten Signal wie diesem Gleichwert schaukelt sie deshalb zwischen 100 % und
        // 96,7 %, und zwei Anzeigen mit verschiedener Vorgeschichte (der Fader fährt hoch, der
        // Eingang davor nicht) stehen im Takt versetzt.
        let fenster = |m: &mut Mixer| {
            m.deck_pegel_vor[0].gehalten_zuruecksetzen();
            m.deck_pegel[0].gehalten_zuruecksetzen();
            let _ = rendere_blockweise(m, 4_800, 480);
            (
                m.deck_pegel_vor_fader(DeckId::A).gehalten(),
                m.deck_pegel(DeckId::A).gehalten(),
            )
        };

        let _ = rendere_blockweise(&mut m, 48_000, 480);
        let (vor_null, nach_null) = fenster(&mut m);
        assert!(
            vor_null > 0.1,
            "Kontrolle: vor dem Fader kommt gar nichts an ({vor_null})"
        );
        assert!(
            abstand_db(nach_null, vor_null).abs() < 0.1,
            "bei Fader 0 dB müssen beide Werte gleich sein: vor {vor_null}, nach {nach_null}"
        );

        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, -20.0));
        let _ = rendere_blockweise(&mut m, 48_000, 480);
        let (vor, nach) = fenster(&mut m);

        let drift = abstand_db(vor, vor_null);
        assert!(
            drift.abs() < 0.2,
            "der Wert VOR dem Fader ist mitgewandert: {drift:.3} dB \
             (vorher {vor_null}, jetzt {vor})"
        );
        let hub = abstand_db(nach, nach_null);
        assert!(
            (hub + 20.0).abs() < 0.5,
            "der Wert HINTER dem Fader fiel um {hub:.3} dB statt um 20,0 \
             (vorher {nach_null}, jetzt {nach})"
        );
    }

    #[test]
    fn testton_erzeugt_ton() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::TestTon(true));
        let puffer = rendere(&mut m, 24_000);
        let s = spitze(&puffer);
        assert!(s > 0.1, "kein hörbarer Pegel, Spitze war {s}");
        assert!(s <= 1.0, "übersteuert: {s}");
    }

    #[test]
    fn testton_nimmt_den_abgesenkten_pegel_vor_dem_einschalten_an() {
        let mut m = Mixer::neu(SR);
        // Derselbe native Weg wie MCP: Regler zuerst, Schalter zuletzt.
        schicke(&mut m, AudioBefehl::TestGainDb(-30.0));
        schicke(&mut m, AudioBefehl::TestFrequenz(1_000.0));
        assert_eq!(m.testton.gain.wert(), db_zu_linear(-30.0));
        assert_eq!(m.testton.frequenz.wert(), 1_000.0);
        schicke(&mut m, AudioBefehl::TestTon(true));
        let puffer = rendere(&mut m, 4_800);
        assert!(spitze(&puffer) <= db_zu_linear(-30.0) + 0.000_01);
        assert!(spitze(&puffer) > db_zu_linear(-31.0));
    }

    #[test]
    fn testton_regler_im_ausklang_bleiben_geglaettet() {
        let mut t = Testton::neu(SR);
        t.schalte(true);
        for _ in 0..4_800 {
            t.naechstes();
        }
        t.schalte(false);
        let alter_gain = t.gain.wert();
        let alte_frequenz = t.frequenz.wert();
        t.setze_gain(db_zu_linear(-30.0));
        t.setze_frequenz(1_000.0);
        assert_eq!(t.gain.wert(), alter_gain);
        assert_eq!(t.frequenz.wert(), alte_frequenz);
        t.naechstes();
        assert!(t.gain.wert() < alter_gain);
        assert!(t.frequenz.wert() > alte_frequenz);
        for _ in 0..48_000 {
            t.naechstes();
        }
        assert!(t.ruht());
        t.setze_gain(db_zu_linear(-40.0));
        assert_eq!(t.gain.wert(), db_zu_linear(-40.0));
    }

    #[test]
    fn testton_einschalten_knackt_nicht() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::TestTon(true));
        let puffer = rendere(&mut m, 48_000);
        let groesster = puffer
            .as_chunks::<KANAELE>()
            .0
            .iter()
            .map(|f| f[0])
            .collect::<Vec<_>>()
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max);
        // Ein 440-Hz-Sinus bei Amplitude 0,25 springt von sich aus um
        // 2*pi*440/48000*0,25 = 0,0144 pro Sample.
        let natuerlich =
            std::f32::consts::TAU * START_FREQUENZ_HZ / SR * db_zu_linear(START_GAIN_DB);
        assert!(
            groesster <= natuerlich * 1.25 + 0.001,
            "Knack beim Einschalten: {groesster}, natürlich wären {natuerlich}"
        );
    }

    #[test]
    fn angebrochener_frame_wird_genullt() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::TestTon(true));
        let mut puffer = vec![99.0f32; 7];
        m.rendere(&mut puffer, KANAELE);
        assert_eq!(puffer[6], 0.0, "Rest muss genullt werden");
    }

    #[test]
    fn null_kanaele_stuerzen_nicht_ab() {
        let mut m = Mixer::neu(SR);
        let mut puffer = vec![1.0f32; 16];
        m.rendere(&mut puffer, 0);
        assert!(puffer.iter().all(|s| *s == 0.0));
    }

    #[test]
    fn bleibt_ueber_lange_zeit_endlich() {
        let mut m = Mixer::neu(SR);
        zwei_decks(&mut m, 0.7);
        schicke(&mut m, AudioBefehl::TestTon(true));
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
        for _ in 0..20 {
            let puffer = rendere(&mut m, 48_000);
            assert!(
                puffer.iter().all(|s| s.is_finite()),
                "NaN oder Inf im Signal"
            );
            assert!(spitze(&puffer) <= 1.0, "über Vollpegel");
        }
    }

    #[test]
    fn zweites_laden_gibt_den_ersten_track_zurueck() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.1, 100)))
                .is_none()
        );
        let verdraengt = m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.1, 200)));
        assert!(
            verdraengt.is_some(),
            "der alte Track muss zur Entsorgung zurückkommen"
        );
    }

    #[test]
    fn streamfenster_und_quellwechsel_geben_jeden_heapbesitz_zurueck() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckStreamLade(DeckId::A, test_stream(7, 2)))
                .is_none()
        );

        let ersetzt = m.befehl(AudioBefehl::DeckStreamFenster(DeckId::A, test_stream(7, 3)));
        assert!(
            matches!(ersetzt, Some(Abfall::DeckStream(s)) if s.epoche() == 2),
            "das ersetzte Fenster muss zum Steuerpfad zurueck"
        );

        let veraltet = m.befehl(AudioBefehl::DeckStreamFenster(DeckId::A, test_stream(7, 1)));
        assert!(
            matches!(veraltet, Some(Abfall::DeckStream(s)) if s.epoche() == 1),
            "auch ein verworfenes Fenster darf nicht im Callback fallen"
        );

        let alter_stream = m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.1, 96_000)));
        assert!(matches!(alter_stream, Some(Abfall::DeckStream(_))));

        let alter_track = m.befehl(AudioBefehl::DeckStreamLade(DeckId::A, test_stream(8, 1)));
        assert!(matches!(alter_track, Some(Abfall::Track(_))));

        let entladen = m.befehl(AudioBefehl::DeckEntlade(DeckId::A));
        assert!(matches!(entladen, Some(Abfall::DeckStream(_))));
    }

    /// Dreimal hintereinander laden und jedes Mal starten — auch beim dritten.
    #[test]
    fn dreimal_laden_und_jedes_mal_starten() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));

        for (runde, wert) in [0.5f32, 0.4, 0.3].into_iter().enumerate() {
            // Ab der zweiten Runde kommt der vorige Track zurück — er darf nicht im Callback
            // fallen gelassen werden.
            let verdraengt = m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(wert, 48_000)));
            assert_eq!(
                verdraengt.is_some(),
                runde > 0,
                "Runde {runde}: der verdrängte Track kam nicht wie erwartet zurück"
            );
            drop(verdraengt);

            // Laden stoppt das Deck — das ist Absicht (`Player::lade`).
            assert!(
                !m.deck(DeckId::A).laeuft(),
                "Runde {runde}: nach dem Laden muss das Deck stehen"
            );

            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            let _ = rendere(&mut m, 4800);
            let ton = eingeschwungen(&rendere(&mut m, 4800));
            assert!(
                m.deck(DeckId::A).laeuft(),
                "Runde {runde}: nach DeckPlay muss das Deck laufen"
            );
            assert!(
                ton > wert * 0.8,
                "Runde {runde}: erwartet wurden rund {wert}, gemessen {ton} — \
                 beim wiederholten Laden bleibt das Deck stumm"
            );
        }
    }

    #[test]
    fn decks_sind_wirklich_unabhaengig() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.4, 48_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        rendere(&mut m, 2_000);
        assert!(m.deck(DeckId::A).laeuft());
        assert!(!m.deck(DeckId::B).laeuft());
        assert!(m.deck(DeckId::A).position() > 0);
        assert_eq!(m.deck(DeckId::B).position(), 0);
    }

    // -- Der Effekt-Slot am Master -----------------------------------------

    /// Ein Slot mit Vorgabewerten, wie ihn die Oberflaeche schickt.
    fn effekt(typ: Effekttyp, send: f32, zeit_s: f32, laenge: f32, daempfung: f32) -> AudioBefehl {
        AudioBefehl::EffektSetzen {
            typ,
            send,
            zeit_s,
            laenge,
            daempfung,
        }
    }

    #[test]
    fn ohne_send_klingt_es_wie_ohne_effekt() {
        let mut ohne = Mixer::neu(SR);
        let mut mit = Mixer::neu(SR);
        for m in [&mut ohne, &mut mit] {
            zwei_decks(m, 0.25);
            schicke(m, AudioBefehl::Crossfader { a: 1.0, b: 1.0 });
        }
        schicke(&mut mit, effekt(Effekttyp::Echo, 0.0, 0.25, 0.5, 0.4));
        let a = rendere(&mut ohne, 24_000);
        let b = rendere(&mut mit, 24_000);
        assert_eq!(a, b, "ein Effekt mit Send 0 darf nichts aendern");
    }

    #[test]
    fn das_echo_kommt_am_master_an() {
        let mut m = Mixer::neu(SR);
        // Ein kurzer Track: 4800 Frames Ton, danach Stille. Was danach noch
        // kommt, kann nur aus dem Echo stammen.
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 4_800)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        // Verzoegerung 0,25 s, kraeftige Rueckkopplung, wenig Daempfung.
        schicke(&mut m, effekt(Effekttyp::Echo, 1.0, 0.25, 0.7, 0.2));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));

        let puffer = rendere(&mut m, 48_000);
        // Ab Frame 9600 (0,2 s) ist der Track laengst zu Ende (4800 Frames
        // = 0,1 s). Ohne Echo waere ab dort Stille.
        let spaet = spitze(&puffer[9_600 * KANAELE..]);
        assert!(
            spaet > 0.01,
            "nach dem Trackende war nichts mehr zu hoeren: {spaet}"
        );
    }

    #[test]
    fn ein_groesserer_send_gibt_mehr_effekt() {
        let messe = |send: f32| {
            let mut m = Mixer::neu(SR);
            assert!(
                m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 4_800)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
            schicke(&mut m, effekt(Effekttyp::Echo, send, 0.25, 0.7, 0.2));
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            let p = rendere(&mut m, 48_000);
            spitze(&p[9_600 * KANAELE..])
        };
        let leise = messe(0.2);
        let laut = messe(1.0);
        assert!(
            laut > leise * 2.0,
            "Send 1,0 ({laut}) muss deutlich mehr geben als 0,2 ({leise})"
        );
    }

    #[test]
    fn der_hall_kommt_am_master_an() {
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 4_800)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        schicke(&mut m, effekt(Effekttyp::Hall, 1.0, 0.0, 0.9, 0.2));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));

        let puffer = rendere(&mut m, 48_000);
        let spaet = spitze(&puffer[24_000 * KANAELE..]);
        assert!(
            spaet > 0.001,
            "eine halbe Sekunde nach dem Trackende war der Hall weg: {spaet}"
        );
    }

    #[test]
    fn der_slot_haelt_nur_einen_effekt() {
        // Umschalten auf Hall darf das Echo nicht weiter fuettern - sonst
        // klaengen beide gleichzeitig, und ein Uebergang waere Matsch.
        let mut m = Mixer::neu(SR);
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 96_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        // Rueckkopplung 0,3: Bei 0,25 s Verzoegerung ist das Echo nach rund 3,4 s unter
        // der Ruheschwelle. Mit 0,7 waeren es zehn Sekunden.
        schicke(&mut m, effekt(Effekttyp::Echo, 1.0, 0.25, 0.3, 0.2));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere(&mut m, 24_000);

        // Jetzt auf Hall: Das Echo bekommt kein Signal mehr und klingt aus.
        schicke(&mut m, effekt(Effekttyp::Hall, 1.0, 0.25, 0.9, 0.2));
        let _ = rendere(&mut m, 312_000);
        assert!(
            m.echo.ruht(),
            "nach dem Umschalten muss das Echo ausgeklungen sein"
        );
    }

    /// Ein dritter Kanal laesst sich auf eine Crossfader-Seite legen.
    ///
    /// Geprueft wird der Ton, nicht der Zustand: Ein Feld richtig zu setzen
    /// heisst noch nicht, dass man es hoert.
    #[test]
    fn ein_dritter_kanal_folgt_dem_crossfader() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(3));

        // Nur Kanal C traegt Ton. So ist die Summe genau sein Beitrag.
        let c = DeckId::neu(2).expect("Kanal 2 gibt es");
        assert!(
            m.befehl(AudioBefehl::DeckLade(c, gleichwert(0.5, 48_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(c, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(c));

        // Vorgabe: Kanal C ist "durch" - der Fader beruehrt ihn nicht.
        schicke(&mut m, AudioBefehl::Crossfader { a: 1.0, b: 0.0 });
        let _ = rendere(&mut m, 4800);
        let durch = eingeschwungen(&rendere(&mut m, 4800));
        assert!(
            durch > 0.4,
            "als 'durch' muss C voll durchlaufen, war {durch}"
        );

        // Jetzt auf Seite B legen - und der Fader steht ganz auf A.
        schicke(
            &mut m,
            AudioBefehl::XfadeSeite(c, crate::server::XfadeSeite::B),
        );
        let _ = rendere(&mut m, 9600);
        let auf_b = eingeschwungen(&rendere(&mut m, 4800));
        assert!(
            auf_b < 0.02,
            "auf Seite B gelegt und der Fader auf A: C muss verstummen, war {auf_b}"
        );

        // Und auf Seite A wird er wieder laut - ohne dass der Fader sich
        // bewegt hat. Genau das ist der Sinn: Umlegen wirkt sofort.
        schicke(
            &mut m,
            AudioBefehl::XfadeSeite(c, crate::server::XfadeSeite::A),
        );
        let _ = rendere(&mut m, 9600);
        let auf_a = eingeschwungen(&rendere(&mut m, 4800));
        assert!(
            auf_a > 0.4,
            "auf Seite A gelegt und der Fader auf A: C muss klingen, war {auf_a}"
        );
    }

    // Die Vorgabe - Kanal 0 auf A, Kanal 1 auf B, alles Weitere durch - belegen die
    // Crossfader-Tests oben: `additive_kurve_haelt_die_mitte`,
    // `crossfader_ganz_links_macht_b_stumm` und ihre Nachbarn.

    /// Ob die Maschine gerade zu unruhig ist, als dass eine absolute Zeitmessung
    /// noch etwas bedeutete.
    ///
    /// Kein Lastmesser des Systems, sondern ein Streuungsmass des eigenen
    /// Prozesses: Dieselbe reine Rechenarbeit zwoelfmal. Auf einer ruhigen Maschine
    /// liegen alle Laeufe dicht beieinander; sobald jemand anders rechnet, wird der
    /// Prozess verdraengt und die Laeufe streuen.
    fn maschinen_streuung() -> f64 {
        use std::time::Instant;
        let mut zeiten = Vec::with_capacity(12);
        for _ in 0..12 {
            let start = Instant::now();
            let mut x = 1u64;
            for i in 0..200_000u64 {
                x = x.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(i);
            }
            std::hint::black_box(x);
            zeiten.push(start.elapsed().as_nanos() as u64);
        }
        zeiten.sort_unstable();
        zeiten[9] as f64 / zeiten[0].max(1) as f64
    }

    /// Ab welcher Streuung eine absolute Zeit nichts mehr aussagt.
    const STREUUNG_GRENZE: f64 = 2.0;
    /// Das Budget: 30 % der Periode je Block. Ein Messziel, keine zugesicherte
    /// Eigenschaft.
    const BUDGET_PROZENT: f64 = 30.0;

    /// Was eine Messreihe kostet: p50, p95, p99, p99,9, Maximum - in Sekunden.
    ///
    /// Eine Funktion, zwei Aufrufer: der Budget-Test und seine Kontrolle.
    /// Waeren es zwei, koennte die Kontrolle eine andere Rechnung pruefen
    /// als die, um die es geht.
    fn verteilung(dauern: &mut [f64]) -> [f64; 5] {
        assert!(!dauern.is_empty(), "eine leere Messreihe ist kein Ergebnis");
        // total_cmp und kein partial_cmp().unwrap(): ein NaN in der Reihe
        // waere sonst ein Panic mitten in der Messung.
        dauern.sort_by(f64::total_cmp);
        let n = dauern.len();
        let bei = |q: f64| dauern[(((n as f64) * q) as usize).min(n - 1)];
        [bei(0.5), bei(0.95), bei(0.99), bei(0.999), dauern[n - 1]]
    }

    /// Baut den vollen Lastfall: alle Kanaele belegt und laufend, Sequenzer
    /// an, Master-Echo an, Isolator und Filter im Eingriff.
    fn lastmixer(bloecke: usize, block: usize) -> Mixer {
        let mut m = Mixer::neu(SR);
        for d in DeckId::alle() {
            // Material fuer Warmlauf und Messung, mit Reserve.
            let noetig = (bloecke + 40) * block;
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, sinuston(0.1, noetig)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
            // Isolator und Filter aus der Mittelstellung: ein ruhender
            // Filter darf uebersprungen werden, ein bewegter nicht.
            schicke(
                &mut m,
                AudioBefehl::DeckEqGain(d, crate::audio::dsp::Band::Mitte, 3.0),
            );
            schicke(&mut m, AudioBefehl::DeckFilter(d, 0.4, 0.7));
            schicke(&mut m, AudioBefehl::DeckPlay(d));
        }
        schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
        schicke_seq(&mut m, SeqBefehl::Bpm(128.0));
        schicke_seq(&mut m, SeqBefehl::Start);
        schicke(
            &mut m,
            AudioBefehl::EffektSetzen {
                typ: crate::audio::Effekttyp::Echo,
                send: 0.4,
                zeit_s: 0.25,
                laenge: 0.5,
                daempfung: 0.3,
            },
        );
        m
    }

    /// Misst `bloecke` Bloecke zu `block` Frames und gibt ihre Dauern zurueck.
    ///
    /// `bremse_s` ist die Kontrolle: eine absichtliche Zusatzarbeit je
    /// Block. Mit 0.0 wird gemessen, was der Code kostet; mit einem Wert
    /// oberhalb des Budgets muss die Auswertung anschlagen.
    fn miss_bloecke(block: usize, bloecke: usize, bremse_s: f64) -> Vec<f64> {
        use std::time::Instant;
        let mut m = lastmixer(bloecke, block);
        // Der Ausgabeblock wird einmal angelegt. Eine Allokation in der gemessenen Strecke
        // waere ein Messfehler - und im Callback ausserdem verboten.
        let mut puffer = vec![0.0f32; block * KANAELE];
        assert!(!puffer.is_empty(), "ein Block ohne Frames misst nichts");
        // Zwanzig Bloecke warmlaufen: Der erste zahlt Cache-Misses und die
        // Rampen, die nichts mit der Dauerlast zu tun haben.
        for _ in 0..20 {
            m.rendere(&mut puffer, KANAELE);
        }

        let mut dauern = Vec::with_capacity(bloecke);
        for i in 0..bloecke {
            let start = Instant::now();
            m.rendere(&mut puffer, KANAELE);
            if bremse_s > 0.0 {
                let bis = std::time::Duration::from_secs_f64(bremse_s);
                while start.elapsed() < bis {
                    std::hint::spin_loop();
                }
            }
            dauern.push(start.elapsed().as_secs_f64());
            let spitze = puffer.iter().fold(0.0f32, |a, x| a.max(x.abs()));
            assert!(
                spitze > 0.001,
                "Block {i} von {bloecke} bei {block} Frames war STILL \
                 (Spitze {spitze}) - das Material ist aufgebraucht, gemessen \
                 wird dann nichts"
            );
        }
        dauern
    }

    /// Dass ruhende Kanaele uebersprungen werden - und nur das.
    ///
    /// *Sechzehn Kanaele kosten nur dann nichts, wenn ein ruhender Kanal
    /// nichts kostet.* Sechzehn Kanaele Platz zu reservieren waere wertlos,
    /// wenn die vierzehn ungenutzten trotzdem gerechnet wuerden.
    #[test]
    fn kosten_je_kanal_sind_gemessen() {
        use std::time::Instant;

        /// Eine Sekunde Ton bei 48 kHz.
        const FRAMES: usize = 48_000;
        /// So viel Material, dass jede Wiederholung noch spielt:
        /// `FRAMES/10` Warmlauf plus dreimal `FRAMES` sind 148 800 Frames.
        const MATERIAL: usize = FRAMES * 4;

        fn baue() -> Mixer {
            let mut m = Mixer::neu(SR);
            for d in DeckId::alle() {
                assert!(
                    m.befehl(AudioBefehl::DeckLade(d, gleichwert(0.1, MATERIAL)))
                        .is_none()
                );
                // `schicke` und nicht `befehl`: Der Rueckgabewert traegt `#[must_use]`, weil ein
                // verdraengter Track im Callback nicht fallen gelassen werden darf.
                schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
                schicke(&mut m, AudioBefehl::DeckPlay(d));
            }
            m
        }

        fn miss(kanaele: u8) -> f64 {
            let m = &mut baue();
            schicke(m, AudioBefehl::KanaeleSetzen(kanaele));
            // Der Ausgabeblock wird einmal angelegt, ausserhalb der Messung.
            let mut puffer = vec![0.0f32; FRAMES * KANAELE];
            let mut warm = vec![0.0f32; (FRAMES / 10) * KANAELE];
            m.rendere(&mut warm, KANAELE);
            let mut bestes = f64::INFINITY;
            for runde in 0..3 {
                let start = Instant::now();
                m.rendere(&mut puffer, KANAELE);
                let dauer = start.elapsed().as_secs_f64();
                // Jede Wiederholung weist nach, dass noch Material laeuft.
                let spitze = puffer.iter().fold(0.0f32, |a, x| a.max(x.abs()));
                assert!(
                    spitze > 0.001,
                    "Runde {runde} mit {kanaele} Kanaelen war STILL \
                     (Spitze {spitze}) - das Material ist aufgebraucht"
                );
                bestes = bestes.min(dauer);
            }
            bestes
        }

        let t2 = miss(2);
        let t16 = miss(MAX_KANAELE as u8);

        println!(
            "Skalierung (KEIN Performancebeleg, siehe callback_budget_wird_eingehalten): \
             2 Kanaele {:.1} ms | {} Kanaele {:.1} ms | je Kanal rund {:.2} ms",
            t2 * 1000.0,
            MAX_KANAELE,
            t16 * 1000.0,
            (t16 - t2) / (MAX_KANAELE as f64 - 2.0) * 1000.0,
        );

        // Die einzige Zusicherung, die dieser Test tragen kann - und sie ist
        // ein Verhaeltnis, also unabhaengig davon, wie belegt die Maschine
        // ist: Waeren ruhende Kanaele nicht uebersprungen, muessten beide
        // Zeiten gleich sein. Beide Mixer halten dieselben sechzehn Decks.
        assert!(
            t16 > t2 * 1.5,
            "sechzehn Kanaele kosten nicht mehr als zwei ({t2:.4} s vs {t16:.4} s) - \
             werden die ruhenden wirklich uebersprungen?"
        );
    }

    /// Ob der Callback unter voller Last im Budget bleibt - blockweise und in
    /// Perzentilen.
    ///
    /// `#[ignore]`: Eine absolute Zeit ist eine Aussage ueber den Rechner.
    #[test]
    #[ignore = "absolute Zeitmessung: braucht eine ruhige Maschine, sonst nicht auswertbar"]
    fn callback_budget_wird_eingehalten() {
        /// Rund zwei Sekunden Ton je Blockgroesse.
        const SEKUNDEN: usize = 2;
        /// 128, 480 und 1024 Frames. 480 sind 10 ms bei 48 kHz; 128 zeigt, ob die Arbeit je
        /// Block ueberwiegt, 1024 das Gegenteil.
        const GROESSEN: [usize; 3] = [128, 480, 1024];

        // ── Erst die Kontrolle, dann die Messung ──────────────────────
        //
        // Eine Zusicherung, die nie ausschlagen kann, ist keine. Deshalb laeuft zuerst ein
        // Durchgang MIT absichtlicher Bremse: 6,0 ms je 480-Frame-Block sind 60 % der
        // 10-ms-Periode und damit das Doppelte des Budgets.
        const GEGENPROBE_BREMSE_S: f64 = 0.006;
        {
            let block = 480usize;
            let periode = block as f64 / f64::from(SR);
            let bloecke = 60;
            let mut d = miss_bloecke(block, bloecke, GEGENPROBE_BREMSE_S);
            let [_, _, p99, _, _] = verteilung(&mut d);
            let anteil = p99 / periode * 100.0;
            println!(
                "Kontrolle: mit {:.1} ms Bremse je Block liegt p99 bei {:.3} ms \
                 = {:.1} % der Periode",
                GEGENPROBE_BREMSE_S * 1000.0,
                p99 * 1000.0,
                anteil
            );
            assert!(
                anteil >= BUDGET_PROZENT,
                "die Kontrolle schlaegt NICHT an: {anteil:.1} % bei einer Bremse von \
                 {:.1} ms - dann kann die Zusicherung darunter nie ausschlagen und \
                 belegt nichts",
                GEGENPROBE_BREMSE_S * 1000.0
            );
        }

        // ── Und jetzt die Messung ──────────────────────────────────────
        let streuung = maschinen_streuung();
        assert!(
            streuung < STREUUNG_GRENZE,
            "NICHT ABGENOMMEN: die Maschine streut um Faktor {streuung:.1} \
             (Grenze {STREUUNG_GRENZE:.1}) - eine absolute Zeitmessung ist hier nicht \
             auswertbar. Das ist KEIN Befund ueber die Engine und KEIN Freispruch: \
             Es ist ein fehlendes Ergebnis. Auf einer ruhigen Maschine wiederholen."
        );

        for block in GROESSEN {
            let bloecke = (SEKUNDEN * SR as usize) / block;
            let periode = block as f64 / f64::from(SR);
            let mut dauern = miss_bloecke(block, bloecke, 0.0);
            let [p50, p95, p99, p999, max] = verteilung(&mut dauern);
            let anteil = |t: f64| t / periode * 100.0;
            println!(
                "Callback unter Last, {} Kanaele + Sequenzer + Echo, {block} Frames \
                 ({:.2} ms Periode), {bloecke} Bloecke:",
                MAX_KANAELE,
                periode * 1000.0,
            );
            println!(
                "  p50 {:.3} | p95 {:.3} | p99 {:.3} | p99,9 {:.3} | max {:.3} ms",
                p50 * 1000.0,
                p95 * 1000.0,
                p99 * 1000.0,
                p999 * 1000.0,
                max * 1000.0,
            );
            println!(
                "  als Anteil der Periode: p50 {:.1} % | p99 {:.1} % | max {:.1} % \
                 (Streuung der Maschine Faktor {:.2})",
                anteil(p50),
                anteil(p99),
                anteil(max),
                streuung,
            );

            assert!(
                p50 < periode,
                "der MEDIAN eines Blocks ({:.3} ms bei {block} Frames) liegt ueber der \
                 Periode ({:.2} ms) - so laeuft nichts in Echtzeit",
                p50 * 1000.0,
                periode * 1000.0
            );
            assert!(
                anteil(p99) < BUDGET_PROZENT,
                "99 von 100 Bloecken bei {block} Frames brauchen bis {:.3} ms - das sind \
                 {:.1} % der Periode, das Messziel sind {BUDGET_PROZENT:.0} %",
                p99 * 1000.0,
                anteil(p99)
            );
        }
    }

    // ── Die Master-Kette

    /// Ein Sinus-Track fester Frequenz und Amplitude.
    ///
    /// Gebraucht, weil der Master-Isolator nur an Frequenzen zu messen
    /// ist: Ein Gleichwert-Track hat kein Band, das man treffen könnte.
    fn sinus_track(hz: f32, amplitude: f32, frames: usize) -> GeteilterTrack {
        let mut daten = vec![0.0f32; frames * 2];
        for (i, paar) in daten.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let x = (std::f32::consts::TAU * hz * (i as f32) / SR).sin() * amplitude;
            paar[0] = x;
            paar[1] = x;
        }
        Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Effektivwert des linken Kanals über die zweite Hälfte des Puffers.
    ///
    /// Die erste Hälfte fällt weg, weil dort die Rampen laufen: Ein Wert, der
    /// das Einschwingen mitmisst, sagt nichts über den eingestellten Zustand.
    fn rms_zweite_haelfte(puffer: &[f32]) -> f64 {
        let rahmen = puffer.as_chunks::<KANAELE>().0;
        let ab = rahmen.len() / 2;
        let werte: Vec<f64> = rahmen[ab..].iter().map(|f| f64::from(f[0])).collect();
        assert!(
            !werte.is_empty(),
            "nach dem Einschwingen blieb nichts übrig"
        );
        (werte.iter().map(|s| s * s).sum::<f64>() / werte.len() as f64).sqrt()
    }

    /// Der Abstand zweier Effektivwerte in Dezibel.
    fn db(a: f64, b: f64) -> f64 {
        20.0 * (a.max(1e-12) / b.max(1e-12)).log10()
    }

    /// Neutrale Master-Regler klingen wie gar keine Master-Befehle.
    ///
    /// Verglichen wird bitweise über 4800 Frames.
    ///
    /// Eine Linkwitz-Riley-Weiche summiert sich flach (unter 0,15 dB, `dsp/eq.rs`),
    /// aber nicht Bit für Bit.
    #[test]
    fn master_neutral_ist_bitgleich() {
        let neutral = crate::audio::dsp::knopf_zu_gain(
            0.5,
            true,
            crate::audio::master::MASTER_BOOST_DB,
            crate::audio::dsp::MIN_EQ_DB,
        );
        assert_eq!(neutral, 1.0, "die neutrale Stellung ist nicht exakt 1,0");

        let baue = |stellung: Option<f32>| -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(1000.0, 0.4, 96_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            if let Some(u) = stellung {
                let g = crate::audio::dsp::knopf_zu_gain(
                    u,
                    true,
                    crate::audio::master::MASTER_BOOST_DB,
                    crate::audio::dsp::MIN_EQ_DB,
                );
                for band in Band::alle() {
                    schicke(&mut m, AudioBefehl::MasterEqGain(band, g));
                }
            }
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            rendere_blockweise(&mut m, 4_800, 480)
        };

        let ohne = baue(None);
        let mit = baue(Some(0.5));
        assert_eq!(ohne.len(), mit.len());
        for (i, (a, b)) in ohne.iter().zip(&mit).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Sample {i} weicht ab: {a} statt {b}"
            );
        }

        // Kontrolle: Ein wirklich verstellter Regler muss ankommen.
        let gedreht = baue(Some(0.4));
        assert!(
            gedreht
                .iter()
                .zip(&ohne)
                .any(|(a, b)| a.to_bits() != b.to_bits()),
            "Kontrolle: eine Stellung von 0,4 hat gar nichts geändert —              dann bewiese der Vergleich oben nichts"
        );
    }

    /// Der Master-Bass-Kill nimmt den Bass-Ton aus der Summe, nicht aus
    /// dem Kanal.
    ///
    /// 60 Hz auf Deck A, 10 kHz auf Deck B. Master-Bass zu: Die Summe fällt um mehr als
    /// 20 dB, wenn nur A läuft, und bleibt stehen, wenn nur B läuft.
    #[test]
    fn master_bass_kill_nimmt_a_aus_der_summe() {
        // `frames`: lang genug, dass 60 Hz überhaupt Perioden hat.
        let baue = |hz: f32, kill: bool| -> (f64, f32) {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(hz, 0.3, 200_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            if kill {
                schicke(&mut m, AudioBefehl::MasterEqGain(Band::Tief, 0.0));
            }
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            let puffer = rendere_blockweise(&mut m, 48_000, 480);
            (
                rms_zweite_haelfte(&puffer),
                m.deck_pegel(DeckId::A).spitze(),
            )
        };

        let (a_offen, a_kanal_offen) = baue(60.0, false);
        let (a_zu, a_kanal_zu) = baue(60.0, true);
        let (b_offen, _) = baue(10_000.0, false);
        let (b_zu, _) = baue(10_000.0, true);

        // Kontrolle zuerst: Ohne Signal bestünde jede Schwelle durch Stille.
        assert!(a_offen > 0.01, "Deck A gibt gar nichts her: {a_offen}");
        assert!(b_offen > 0.01, "Deck B gibt gar nichts her: {b_offen}");

        let fall_a = -db(a_zu, a_offen);
        assert!(
            fall_a > 20.0,
            "Master-Bass zu: 60 Hz fiel nur um {fall_a:.1} dB              (offen {a_offen:.5}, zu {a_zu:.5})"
        );

        let fall_b = -db(b_zu, b_offen);
        assert!(
            fall_b < 3.0,
            "Master-Bass zu: 10 kHz verlor {fall_b:.1} dB — das ist kein Isolator,              sondern ein Lautstärkeregler (offen {b_offen:.5}, zu {b_zu:.5})"
        );

        let kanal_db = db(f64::from(a_kanal_zu), f64::from(a_kanal_offen));
        assert!(
            kanal_db.abs() < 0.2,
            "der Kanalpegel ist mitgewandert: {kanal_db:.3} dB              (offen {a_kanal_offen}, zu {a_kanal_zu})"
        );
    }

    /// Ein NaN am Master-Isolator wird verworfen, nicht durchgereicht.
    ///
    /// `f32::clamp` lässt NaN durch — es ist weder kleiner noch grösser als
    /// die Grenzen. Ein NaN im Bandfaktor vergiftete die Weiche dauerhaft:
    /// Ab dem ersten NaN gäbe sie NaN aus, und das ist am Ausgang eine
    /// stumme Karte (die Klemme macht daraus 0,0) ohne jeden Hinweis.
    #[test]
    fn ein_nan_am_master_wird_verworfen() {
        let baue = |befehl: Option<AudioBefehl>| -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(1000.0, 0.4, 96_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            if let Some(b) = befehl {
                schicke(&mut m, b);
            }
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            rendere_blockweise(&mut m, 2_400, 480)
        };

        let ohne = baue(None);
        let mit_nan = baue(Some(AudioBefehl::MasterEqGain(Band::Tief, f32::NAN)));
        for (i, (a, b)) in ohne.iter().zip(&mit_nan).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Sample {i}: ein NaN-Befehl hat den Klang verändert ({a} statt {b})"
            );
        }
        assert!(
            ohne.iter().all(|s| s.is_finite()),
            "im Ausgang steht ein NaN"
        );

        // Kontrolle: An derselben Stelle wirkt ein gültiger Befehl sehr wohl.
        let mit_kill = baue(Some(AudioBefehl::MasterEqGain(Band::Tief, 0.0)));
        assert!(
            mit_kill
                .iter()
                .zip(&ohne)
                .any(|(a, b)| a.to_bits() != b.to_bits()),
            "Kontrolle: auch ein gültiger Bandfaktor kam nicht an"
        );
    }

    /// Der Master-Tiefpass nimmt die Höhen aus der Summe, nicht aus dem
    /// Kanal.
    ///
    /// 10 kHz auf Deck A, Master-Tiefpass ganz zu: Die Summe fällt um mehr als 30 dB,
    /// der Kanalpegel bleibt stehen.
    #[test]
    fn master_tiefpass_zu_nimmt_hoehen() {
        let baue = |stellung: f32| -> (f64, f32) {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(10_000.0, 0.3, 200_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            schicke(
                &mut m,
                AudioBefehl::MasterFilter(
                    crate::audio::dsp::Filterart::Sweep,
                    stellung,
                    crate::audio::dsp::Q_NEUTRAL,
                ),
            );
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            let puffer = rendere_blockweise(&mut m, 48_000, 480);
            (
                rms_zweite_haelfte(&puffer),
                m.deck_pegel(DeckId::A).spitze(),
            )
        };

        let (offen, kanal_offen) = baue(0.0);
        let (zu, kanal_zu) = baue(-1.0);
        assert!(offen > 0.01, "ohne Filter kommt gar nichts an: {offen}");

        let fall = -db(zu, offen);
        assert!(
            fall > 30.0,
            "Master-Tiefpass ganz zu: 10 kHz fiel nur um {fall:.1} dB              (offen {offen:.6}, zu {zu:.6})"
        );

        let kanal_db = db(f64::from(kanal_zu), f64::from(kanal_offen));
        assert!(
            kanal_db.abs() < 0.2,
            "der Kanalpegel ist mitgewandert: {kanal_db:.3} dB"
        );
    }

    /// In der Totzone ist der Master-Filter bitgleich durchsichtig.
    #[test]
    fn master_filter_totzone_ist_bitgleich() {
        let baue = |stellung: Option<f32>| -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(1000.0, 0.4, 96_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            if let Some(u) = stellung {
                schicke(
                    &mut m,
                    AudioBefehl::MasterFilter(
                        crate::audio::dsp::Filterart::Sweep,
                        u,
                        crate::audio::dsp::Q_NEUTRAL,
                    ),
                );
            }
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            rendere_blockweise(&mut m, 4_800, 480)
        };

        let ohne = baue(None);
        // 0,01 liegt innerhalb der Totzone von 0,02 — der Filter tut nichts.
        for u in [0.0, 0.01, -0.01] {
            let mit = baue(Some(u));
            for (i, (a, b)) in ohne.iter().zip(&mit).enumerate() {
                assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "Stellung {u}: Sample {i} weicht ab ({a} statt {b})"
                );
            }
        }

        // Kontrolle: Knapp ausserhalb der Totzone wirkt er.
        let gedreht = baue(Some(-0.5));
        assert!(
            gedreht
                .iter()
                .zip(&ohne)
                .any(|(a, b)| a.to_bits() != b.to_bits()),
            "Kontrolle: eine Stellung von −0,5 hat gar nichts geändert"
        );
    }

    /// Der Limiter hält die Decke — und er klemmt nicht, er regelt.
    ///
    /// Vollausschlag-Sinus auf einem Kanal, Summenregler +6 dB: Der rohe
    /// Master steht damit bei 2,0. Mit Limiter bleibt die Spitze am Ausgang
    /// unter der Decke von 0,891, und zwischen zwei Nachbarsamples liegt kein
    /// Sprung über 0,05 — sonst wäre es eine Klemme mit Umweg.
    #[test]
    fn limiter_haelt_die_decke() {
        let baue = |stufe: u8| -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(60.0, 1.0, 200_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            schicke(&mut m, AudioBefehl::MasterGainDb(6.0));
            schicke(&mut m, AudioBefehl::LimiterSetzen(stufe));
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            rendere_blockweise(&mut m, 48_000, 480)
        };

        // Kontrolle zuerst: ohne Limiter läuft der Ausgang in den Soft-Clip.
        let aus = baue(0);
        let spitze_aus = spitze(&aus);
        assert!(
            (spitze_aus - 1.0).abs() < 1e-6,
            "ohne Limiter müsste die Klemme greifen, Spitze war {spitze_aus}"
        );

        let an = baue(1);
        let spitze_an = spitze(&an);
        println!("Limiter: Spitze aus {spitze_aus:.4}, an {spitze_an:.4}");
        assert!(
            spitze_an <= 0.891,
            "mit Limiter steht die Spitze bei {spitze_an}, erlaubt sind 0,891"
        );
        assert!(
            spitze_an > 0.5,
            "mit Limiter ist gar nichts mehr da: {spitze_an}"
        );

        // Kein Sprung: gemessen ab Sample 4800, also hinter dem Einschwingen
        // der Hülle des Decks.
        let links: Vec<f32> = an.as_chunks::<KANAELE>().0.iter().map(|f| f[0]).collect();
        let (wo, groesster) = links[4_800..]
            .windows(2)
            .enumerate()
            .map(|(i, w)| (i + 4_800, (w[1] - w[0]).abs()))
            .fold((0usize, 0.0f32), |a, b| if b.1 > a.1 { b } else { a });
        println!("groesster Nachbarsprung {groesster:.5} bei Sample {wo}");
        assert!(
            groesster < 0.05,
            "der Limiter springt: {groesster} bei Sample {wo} — das ist eine \
             Klemme, kein Limiter"
        );
    }

    /// Ein Fingerabdruck über alle Bits eines Blocks.
    ///
    /// Eine Summe oder eine Spitze übersieht ein einzelnes verschobenes
    /// Sample; dieser Faltwert nicht. Er ist der ganze Zweck von
    /// [`limiter_klingt_wie_vor_der_reduktionsanzeige`].
    fn fingerabdruck(puffer: &[f32]) -> u64 {
        let mut h: u64 = 0xcbf2_9ce4_8422_2325;
        for x in puffer {
            h ^= u64::from(x.to_bits());
            h = h.wrapping_mul(0x0100_0000_01b3);
        }
        h
    }

    /// Der Klang des Limiters, als Zahl festgehalten.
    ///
    /// Eine Anzeige liest nur — der Signalweg muss Bit für Bit derselbe bleiben.
    ///
    /// Die zwei Zahlen unten sind die festgehaltenen Fingerabdrücke.
    #[test]
    #[cfg_attr(
        not(windows),
        ignore = "Die Zahlen gelten bitgenau nur mit der Mathematikbibliothek von Windows"
    )]
    fn limiter_klingt_wie_vor_der_reduktionsanzeige() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(
                DeckId::A,
                sinus_track(60.0, 1.0, 200_000)
            ))
            .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::MasterGainDb(6.0));
        schicke(&mut m, AudioBefehl::LimiterSetzen(1));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let aus = rendere_blockweise(&mut m, 48_000, 480);

        let fp = fingerabdruck(&aus);
        let sp = spitze(&aus);
        println!("Fingerabdruck 0x{fp:016x}, Spitze 0x{:08x}", sp.to_bits());
        assert_eq!(
            fp, 0xe51a_799d_b214_1849,
            "der begrenzte Ausgang hat sich geändert"
        );
        assert_eq!(
            sp.to_bits(),
            0x3f51_a6c2,
            "die Spitze des begrenzten Ausgangs hat sich geändert (0,8190)"
        );
    }

    /// Ein Track, der erst nach `stille` Frames einsetzt.
    ///
    /// Gebraucht für die Latenzmessung: Ein Gleichwert von Anfang an hat
    /// keine Flanke, an der man eine Verzögerung ablesen könnte.
    fn stufen_track(stille: usize, pegel: f32, frames: usize) -> GeteilterTrack {
        let mut daten = vec![0.0f32; frames * 2];
        for (i, paar) in daten.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let x = if i < stille { 0.0 } else { pegel };
            paar[0] = x;
            paar[1] = x;
        }
        Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    /// Ausgeschaltet kostet der Limiter null Latenz — und ist bitgleich.
    ///
    /// Ohne Limiter steht der erste Ausschlag genau dort, wo der Track einsetzt.
    /// Kontrolle: Eingeschaltet steht er 72 Frames später (1,5 ms bei 48 kHz) — sonst
    /// prüfte der Test die Verzögerung gar nicht.
    #[test]
    fn limiter_aus_hat_im_legacy_modus_keine_latenz() {
        /// Der erste Frame, in dem überhaupt etwas ansteht.
        fn erster_ausschlag(puffer: &[f32]) -> usize {
            puffer
                .as_chunks::<KANAELE>()
                .0
                .iter()
                .position(|f| f[0].abs() > 1e-9)
                .expect("irgendwann muss etwas kommen")
        }

        const STILLE: usize = 9_600;
        let baue = |stufe: Option<u8>| -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    stufen_track(STILLE, 0.5, 96_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            if let Some(st) = stufe {
                schicke(&mut m, AudioBefehl::LimiterSetzen(st));
            }
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            rendere_blockweise(&mut m, 12_000, 480)
        };

        let aus = baue(Some(0));
        let an = baue(Some(1));
        let erst_aus = erster_ausschlag(&aus);
        let erst_an = erster_ausschlag(&an);
        let frames = crate::audio::master::lookahead_frames(SR);
        println!(
            "erster Ausschlag: aus bei {erst_aus}, an bei {erst_an} \
             (Flanke {STILLE}, Leitung {frames} Frames)"
        );
        assert_eq!(
            erst_aus, STILLE,
            "ohne Limiter muss der Ton genau an der Flanke anstehen"
        );
        // Kontrolle: eingeschaltet kommt er wirklich später, und zwar um
        // genau die Länge der Leitung.
        assert_eq!(
            erst_an,
            STILLE + frames,
            "mit Limiter müsste der Ton {frames} Frames später anstehen"
        );

        // Und bitgleich: Ohne Limiter ist der Puffer derselbe wie ohne jeden
        // Limiter-Befehl.
        let ohne_befehl = baue(None);
        for (i, (a, b)) in ohne_befehl.iter().zip(&aus).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Sample {i}: Limiter 0 ist nicht bitgleich zu gar keinem Befehl"
            );
        }
    }

    /// Den Limiter mitten im Ton umzuschalten knackt nicht.
    ///
    /// Der Sinus springt von sich aus um 0,020 je Sample.
    #[test]
    fn limiter_umschalten_knackt_nicht() {
        /// Grösster Sprung zwischen zwei Nachbarsamples, ab `ab`.
        fn groesster_sprung(puffer: &[f32], ab: usize) -> (usize, f32) {
            let links: Vec<f32> = puffer
                .as_chunks::<KANAELE>()
                .0
                .iter()
                .map(|f| f[0])
                .collect();
            links[ab..]
                .windows(2)
                .enumerate()
                .map(|(i, w)| (i + ab, (w[1] - w[0]).abs()))
                .fold((0usize, 0.0f32), |a, b| if b.1 > a.1 { b } else { a })
        }

        // Ein Lauf: 12 000 Frames einschwingen, dann `schaltungen` der Reihe
        // nach im Abstand von 6000 Frames.
        let baue = |schaltungen: &[u8]| -> Vec<f32> {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    DeckId::A,
                    sinus_track(300.0, 0.5, 200_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
            schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
            let mut alles = rendere_blockweise(&mut m, 12_000, 480);
            for st in schaltungen {
                schicke(&mut m, AudioBefehl::LimiterSetzen(*st));
                alles.extend_from_slice(&rendere_blockweise(&mut m, 6_000, 480));
            }
            alles
        };

        // Kontrolle zuerst: ohne jede Umschaltung ist nur der Sinus da.
        let ruhig = baue(&[]);
        let (wo_r, sprung_r) = groesster_sprung(&ruhig, 4_800);
        println!("ohne Umschaltung: groesster Sprung {sprung_r:.5} bei {wo_r}");
        assert!(
            sprung_r < 0.03,
            "Kontrolle: schon ohne Umschaltung springt es um {sprung_r} — \
             dann misst der Test nicht die Umschaltung"
        );

        // An, aus, an: drei Übergänge in einem Lauf.
        let geschaltet = baue(&[1, 0, 3]);
        let (wo, sprung) = groesster_sprung(&geschaltet, 4_800);
        println!("mit Umschaltung: groesster Sprung {sprung:.5} bei {wo}");
        assert!(
            sprung < 0.05,
            "der Limiter klickt beim Umschalten: Sprung {sprung} bei Sample {wo}"
        );
    }

    /// Nach dem Ausschalten findet der Mixer wieder in die Ruhe.
    ///
    /// Mitten in einer lauten Stelle ausgeschaltet, darf sein Gain nicht auf dem
    /// letzten Wert einfrieren: Die Blende ist nach 92 ms unten, der Gain bräuchte mit
    /// τ = 100 ms rund 900 ms, und der Mixer käme nie zur Ruhe.
    #[test]
    fn limiter_aus_findet_zurueck_in_die_ruhe() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(
                DeckId::A,
                sinus_track(300.0, 1.0, 200_000)
            ))
            .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::MasterGainDb(6.0));
        schicke(&mut m, AudioBefehl::LimiterSetzen(1));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        let laut = rendere_blockweise(&mut m, 24_000, 480);

        // Kontrolle: Hat der Limiter wirklich zugefasst? Die Spitze muss
        // unter der Decke liegen, obwohl der rohe Master bei 2,0 steht.
        let s = spitze(&laut);
        assert!(
            s <= 0.891,
            "Kontrolle: der Limiter hat gar nicht geregelt, Spitze {s}"
        );

        // Mitten in der lauten Stelle ausschalten, dann alles abräumen.
        schicke(&mut m, AudioBefehl::LimiterSetzen(0));
        schicke(&mut m, AudioBefehl::MasterGainDb(0.0));
        let _ = m.befehl(AudioBefehl::DeckEntlade(DeckId::A));

        // Zwei Sekunden reichen: Die Blende braucht 92 ms, die Filter klingen in
        // Millisekunden aus.
        let _ = rendere_blockweise(&mut m, 96_000, 480);
        assert!(
            m.alles_ruht(),
            "nach dem Ausschalten findet der Mixer nicht in die Ruhe zurück"
        );
    }

    // ── Der Sequenzer als Quelle eines Kanals

    /// Ein Mixer mit einem Kanal, auf dem eine Kick auf jedem Viertel
    /// läuft — die Vorlage aller vier Tests darunter.
    ///
    /// Ein Kanal und nicht zwei: Kanal 1 liegt auf Crossfader-Seite A, Kanal 2 auf B.
    /// Mit beiden hätte die Messung am Master einen zweiten, stummen Zug mitgeschleppt,
    /// ohne etwas zu gewinnen.
    fn seq_auf_einem_kanal() -> Mixer {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        for schritt in [0u8, 4, 8, 12] {
            schicke_seq(
                &mut m,
                SeqBefehl::Schritt(crate::audio::Stimme::Kick, schritt, true),
            );
        }
        schicke_seq(&mut m, SeqBefehl::GainDb(0.0));
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke_seq(&mut m, SeqBefehl::Start);
        m
    }

    /// Auf einem Kanal gilt dessen Fader und nicht der Hörpegel: −30 dB und „Satt“ ändern am Kanal kein Bit, auch nicht
    /// an einer Stimme, die auf ihn übertragen ist. Kontrolle ist die Summe: Dort sind es 30 dB, und „Satt“ gibt der
    /// Kick einen Teil davon zurück.
    #[test]
    fn der_hoerpegel_gilt_der_summe_und_keinem_kanal() {
        let lauf = |ziel: Option<DeckId>, db: f32, satt: bool| {
            let mut m = seq_auf_einem_kanal();
            schicke_seq(&mut m, SeqBefehl::Stop);
            schicke_seq(&mut m, SeqBefehl::GainDb(db));
            schicke(&mut m, AudioBefehl::Satt(satt));
            schicke_seq(&mut m, SeqBefehl::Ziel(ziel));
            // Blende und Rampen zu Ende gleiten lassen, dann erst spielen.
            let _ = rendere_blockweise(&mut m, 24_000, 480);
            schicke_seq(&mut m, SeqBefehl::Start);
            rendere_blockweise(&mut m, 48_000, 480)
        };
        let kanal = lauf(Some(DeckId::A), 0.0, false);
        assert!(rms(&kanal) > 0.01, "der Beat klingt auf dem Kanal");
        assert!(
            lauf(Some(DeckId::A), -30.0, true) == kanal,
            "der Kanal hört vom Regler nichts"
        );

        let summe = rms(&lauf(None, 0.0, false));
        let leise = rms(&lauf(None, -30.0, false));
        let abstand = 20.0 * (leise / summe).log10();
        assert!((abstand + 30.0).abs() < 0.3, "an der Summe {abstand} dB");
        let satt = rms(&lauf(None, -30.0, true));
        assert!(
            satt > 1.3 * leise && satt < 0.3 * summe,
            "„Satt“: {satt}, ohne {leise}, bei 0 dB {summe}"
        );

        let uebertragen = |db: f32| {
            let mut m = seq_auf_einem_kanal();
            schicke_seq(&mut m, SeqBefehl::GainDb(db));
            schicke_seq(&mut m, SeqBefehl::Transfer(DeckId::A, 0b1));
            let _ = rendere_blockweise(&mut m, 24_000, 480);
            m.deck_pegel(DeckId::A).rms()
        };
        assert!(uebertragen(0.0) > 0.01, "die Stimme liegt auf dem Kanal");
        assert_eq!(uebertragen(-30.0), uebertragen(0.0));
    }

    #[test]
    fn globaler_beat_wird_direkt_und_im_zielkanal_gemessen() {
        use super::super::ohr::quellen::{GLOBAL, SourceTelemetry};
        for target in [None, Some(DeckId::A)] {
            let mut mixer = seq_auf_einem_kanal();
            mixer.ear_sources.enabled = true;
            schicke_seq(&mut mixer, SeqBefehl::Ziel(target));
            let telemetry = SourceTelemetry::default();
            let mut peak = 0.0f32;
            let mut lufs = None;
            for _ in 0..100 {
                mixer.rendere(&mut [0.0; 960], 2);
                mixer.ear_sources.publish(&telemetry);
                let source = telemetry.read().unwrap()[GLOBAL];
                peak = peak.max(source.rms);
                lufs = source.momentary_lufs.or(lufs);
            }
            assert!(peak > 0.01, "kein Beat am Weg {target:?}");
            assert!(lufs.is_some(), "keine Lautheit am Weg {target:?}");
            schicke_seq(&mut mixer, SeqBefehl::Stop);
            let _ = rendere_blockweise(&mut mixer, 96_000, 480);
            mixer.ear_sources.publish(&telemetry);
            assert_eq!(telemetry.read().unwrap()[GLOBAL].rms, 0.0);
            // Ein geschlossener Crossfader muss auch den Quellenmesser treffen.
            if target.is_some() {
                schicke_seq(&mut mixer, SeqBefehl::Start);
                schicke(&mut mixer, AudioBefehl::Crossfader { a: 0.0, b: 1.0 });
                let _ = rendere_blockweise(&mut mixer, 48_000, 480);
                mixer.ear_sources.publish(&telemetry);
                assert_eq!(telemetry.read().unwrap()[GLOBAL].rms, 0.0);
            }
        }
    }

    #[test]
    fn quellenmessung_laesst_die_audioausgabe_bitgleich() {
        let mut without = seq_auf_einem_kanal();
        let mut with = seq_auf_einem_kanal();
        with.ear_sources.enabled = true;
        for _ in 0..100 {
            let mut reference = [0.0; 960];
            let mut measured = [0.0; 960];
            without.rendere(&mut reference, 2);
            with.rendere(&mut measured, 2);
            assert_eq!(reference, measured);
        }
    }

    #[test]
    fn decksequenzer_hat_eigenen_messer_ohne_heap_im_renderpfad() {
        use super::super::ohr::quellen::{GLOBAL, SourceTelemetry};
        for deck in [DeckId::A, DeckId::B] {
            let mut mixer = Mixer::neu(SR);
            mixer.ear_sources.enabled = true;
            schicke(
                &mut mixer,
                AudioBefehl::SeqDeckSetzen(deck, Some(Box::new(Sequenzer::neu(SR)))),
            );
            for step in [0, 4, 8, 12] {
                schicke(
                    &mut mixer,
                    SeqBefehl::Schritt(Stimme::Kick, step, true).an(Seqadresse::Deck(deck)),
                );
            }
            schicke(&mut mixer, SeqBefehl::Start.an(Seqadresse::Deck(deck)));
            let telemetry = SourceTelemetry::default();
            let mut peak = 0.0f32;
            for _ in 0..100 {
                crate::haufenzaehler::nullen();
                mixer.rendere(&mut [0.0; 960], 2);
                mixer.ear_sources.publish(&telemetry);
                assert_eq!(crate::haufenzaehler::rufe(), 0);
                assert_eq!(crate::haufenzaehler::freigegeben(), 0);
                let readings = telemetry.read().unwrap();
                peak = peak.max(readings[1 + deck.index()].rms);
                assert_eq!(readings[GLOBAL].rms, 0.0);
            }
            assert!(peak > 0.01);
            schicke(&mut mixer, AudioBefehl::Crossfader { a: 0.0, b: 0.0 });
            let _ = rendere_blockweise(&mut mixer, 48_000, 480);
            mixer.ear_sources.publish(&telemetry);
            assert_eq!(telemetry.read().unwrap()[1 + deck.index()].rms, 0.0);
        }
    }

    #[test]
    fn schnittspieler_liefert_ton_und_pause_liefert_null() {
        use super::super::ohr::quellen::{CUT, GLOBAL, SourceTelemetry};
        use super::super::schnitt::{BLOCK_FRAMES, ringe};
        let mut mixer = Mixer::neu(SR);
        mixer.ear_sources.enabled = true;
        let (mut renderer, player) = ringe();
        mixer.verbinde_schnitt(player);
        for index in 0..16 {
            let mut block = renderer.leer.pop().unwrap();
            block.ab = (index * BLOCK_FRAMES) as u64;
            block.len = BLOCK_FRAMES;
            block.epoche = 0;
            for (frame, pair) in block.daten.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let tone = (std::f32::consts::TAU * 1000.0 * frame as f32 / SR).sin() * 0.25;
                *pair = [tone, tone];
            }
            assert!(renderer.voll.push(block).is_ok());
        }
        schicke(
            &mut mixer,
            AudioBefehl::SchnittFrames((16 * BLOCK_FRAMES) as u64),
        );
        schicke(&mut mixer, AudioBefehl::SchnittPlay(true));
        let _ = rendere_blockweise(&mut mixer, 24_000, 480);
        let telemetry = SourceTelemetry::default();
        mixer.ear_sources.publish(&telemetry);
        let readings = telemetry.read().unwrap();
        assert!(readings[CUT].rms > 0.01);
        assert!(readings[CUT].momentary_lufs.is_some());
        assert_eq!(readings[GLOBAL].rms, 0.0);
        schicke(&mut mixer, AudioBefehl::SchnittPlay(false));
        let _ = rendere_blockweise(&mut mixer, 48_000, 480);
        mixer.ear_sources.publish(&telemetry);
        assert_eq!(telemetry.read().unwrap()[CUT].rms, 0.0);
    }

    /// Effektivwert der linken Seite über den ganzen Puffer.
    ///
    /// Eine eigene und keine geliehene: Die vorhandene steckt als
    /// verschachtelte Funktion in `zwei_gleiche_decks_sind_lauter`.
    fn rms(puffer: &[f32]) -> f64 {
        let links: Vec<f64> = puffer
            .as_chunks::<KANAELE>()
            .0
            .iter()
            .map(|f| f64::from(f[0]))
            .collect();
        assert!(!links.is_empty(), "leerer Puffer");
        (links.iter().map(|x| x * x).sum::<f64>() / links.len() as f64).sqrt()
    }

    /// Der Beat läuft durch den Kanalzug.
    #[test]
    fn der_sequenzer_laeuft_durch_den_kanalzug() {
        let mut neutral = seq_auf_einem_kanal();
        schicke_seq(&mut neutral, SeqBefehl::Ziel(Some(DeckId::A)));
        let offen = rms(&rendere_blockweise(&mut neutral, 48_000, 480));

        let mut gekillt = seq_auf_einem_kanal();
        schicke_seq(&mut gekillt, SeqBefehl::Ziel(Some(DeckId::A)));
        schicke(
            &mut gekillt,
            AudioBefehl::DeckEqGain(DeckId::A, Band::Tief, 0.0),
        );
        let zu = rms(&rendere_blockweise(&mut gekillt, 48_000, 480));

        // Kontrolle zuerst: Ohne sie bestünde der Test auch dann, wenn
        // beide Zahlen null wären.
        assert!(
            offen > 0.01,
            "der Beat muss auf dem Kanal überhaupt ankommen, RMS war {offen}"
        );
        println!("Kanalzug: offen {offen:.5}, Bass gekillt {zu:.5}");
        assert!(
            zu < offen * 0.5,
            "ein Kill auf dem Bass-Band muss die Kick treffen: offen {offen}, gekillt {zu}"
        );
    }

    /// `None` ändert nichts — Sample für Sample.
    #[test]
    fn seq_ziel_none_ist_bitgleich_zu_vorher() {
        let mut unberuehrt = seq_auf_einem_kanal();
        let vorher = rendere_blockweise(&mut unberuehrt, 24_000, 480);

        let mut gesetzt = seq_auf_einem_kanal();
        schicke_seq(&mut gesetzt, SeqBefehl::Ziel(None));
        let nachher = rendere_blockweise(&mut gesetzt, 24_000, 480);
        assert_eq!(vorher, nachher, "`SeqZiel(None)` darf nichts ändern");

        // Kontrolle: Auf den Kanal gelegt klingt es anders — sonst
        // hätte der Vergleich oben nichts zu bedeuten. Der Unterschied ist
        // der Kanalfader-Startwert und die Rampen des Zugs.
        let mut auf_kanal = seq_auf_einem_kanal();
        schicke_seq(&mut auf_kanal, SeqBefehl::Ziel(Some(DeckId::A)));
        let anders = rendere_blockweise(&mut auf_kanal, 24_000, 480);
        assert_ne!(
            vorher, anders,
            "auf dem Kanal muss der Weg ein anderer sein — sonst misst dieser Test nichts"
        );
    }

    /// Der Abspielkopf läuft weiter, auch wenn der Sequenzer den Kanal
    /// hat.
    ///
    /// Sonst bliebe er stehen, und ein laufender Track fiele beim Zurückschalten aus
    /// dem Takt — nach einer Sekunde um eine ganze Sekunde.
    #[test]
    fn das_deck_laeuft_weiter_wenn_der_sequenzer_seinen_kanal_hat() {
        let mut ohne = seq_auf_einem_kanal();
        assert!(
            ohne.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 96_000)))
                .is_none()
        );
        schicke(&mut ohne, AudioBefehl::DeckPlay(DeckId::A));
        let _ = rendere_blockweise(&mut ohne, 48_000, 480);
        let frei = ohne.deck(DeckId::A).position();

        let mut mit = seq_auf_einem_kanal();
        assert!(
            mit.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 96_000)))
                .is_none()
        );
        schicke(&mut mit, AudioBefehl::DeckPlay(DeckId::A));
        schicke_seq(&mut mit, SeqBefehl::Ziel(Some(DeckId::A)));
        let belegt = rendere_blockweise(&mut mit, 48_000, 480);
        let unter_dem_beat = mit.deck(DeckId::A).position();

        assert!(frei > 0, "die Kontrolle muss sich überhaupt bewegt haben");
        assert_eq!(
            frei, unter_dem_beat,
            "der Abspielkopf muss unter dem Sequenzer genauso weit laufen"
        );
        // Und hörbar ist der Track dabei nicht: Was aus dem Kanal kommt,
        // ist der Beat — also nicht der Gleichwert 0,5 des Tracks.
        let mitte = belegt[24_000];
        assert!(
            mitte.abs() < 0.4,
            "im Kanal muss der Beat stehen, nicht der Gleichwert des Tracks ({mitte})"
        );
    }

    /// Der Quellenwechsel ist eine Blende: `seq_anteil` läuft über `TAU_XFADE_MS`; ein
    /// Sprung wäre ein hörbarer Klick.
    ///
    /// Der Sequenzer steht dabei still, und das ist Absicht.
    #[test]
    fn der_quellenwechsel_ist_eine_blende() {
        let mut m = seq_auf_einem_kanal();
        schicke_seq(&mut m, SeqBefehl::Stop);
        // Ein Gleichwert auf dem Deck: Was blendet, ist dann genau er —
        // nichts Zufälliges.
        assert!(
            m.befehl(AudioBefehl::DeckLade(DeckId::A, gleichwert(0.5, 96_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        // Eine halbe Sekunde, damit Trim- und Faderrampe eingelaufen sind.
        let vorlauf = rendere_blockweise(&mut m, 24_000, 480);
        let vorher = vorlauf[vorlauf.len() - 2].abs();

        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::A)));
        // 100 ms — fünfmal so lang wie die Blende brauchen darf.
        let danach = rendere_blockweise(&mut m, 4_800, 480);

        let frames = danach.as_chunks::<KANAELE>().0;
        let mut groesster = 0.0f32;
        let mut wo = 0usize;
        for (i, paar) in frames.windows(2).enumerate() {
            let d = (paar[1][0] - paar[0][0]).abs();
            if d > groesster {
                groesster = d;
                wo = i;
            }
        }
        // 20 ms sind 960 Frames bei 48 kHz.
        let nach_20ms = frames[960][0].abs();
        println!(
            "Quellenwechsel: vorher {vorher:.4}, größter Sprung {groesster:.4} bei Frame {wo}, \
             nach 20 ms {nach_20ms:.6}"
        );

        // Kontrolle zuerst: Ohne sie bestünde der Test auch an einem
        // Kanal, an dem gar nichts anlag.
        assert!(
            vorher > 0.2,
            "es muss überhaupt etwas zu blenden geben, der Kanal stand bei {vorher}"
        );
        assert!(
            groesster < 0.05,
            "der Wechsel muss blenden, nicht springen: größter Sprung {groesster} (ohne Blende: 0,304)"
        );
        assert!(
            nach_20ms < vorher * 0.01,
            "nach 20 ms muss die Blende durch sein: {nach_20ms} von {vorher}"
        );
    }

    /// Ein Wechsel von Kanal zu Kanal geht über die Null.
    ///
    /// Sonst spränge der Beat von einem Zug in den anderen — zwei
    /// Sprungstellen statt einer Blende. Der Callback löst das ohne
    /// Sonderfall: Zeigt der Sollwert woandershin als der geführte Kanal,
    /// blendet er erst aus und stellt dann um.
    #[test]
    fn ein_wechsel_von_kanal_zu_kanal_geht_ueber_die_null() {
        let mut m = seq_auf_einem_kanal();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::B, 0.0));
        // Kanal 2 liegt per Vorgabe auf Crossfader-Seite B; für die
        // Messung im Kanal selbst spielt das keine Rolle — `deck_pegel`
        // greift davor ab.
        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::A)));
        let _ = rendere_blockweise(&mut m, 24_000, 480);

        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::B)));
        let _ = rendere_blockweise(&mut m, 24_000, 480);

        let auf_zwei = m.deck_pegel(DeckId::B).rms();
        let auf_eins = m.deck_pegel(DeckId::A).rms();
        println!("Kanalwechsel: Kanal 1 {auf_eins:.5}, Kanal 2 {auf_zwei:.5}");
        assert!(
            auf_zwei > 0.01,
            "nach dem Wechsel muss Kanal 2 den Beat haben, er stand bei {auf_zwei}"
        );
        assert!(
            auf_eins < auf_zwei * 0.1,
            "und Kanal 1 darf ihn nicht mehr haben: {auf_eins} gegen {auf_zwei}"
        );
    }

    /// Eine kleinere Kanalzahl löst die Zuweisung — und sie springt
    /// dabei nicht.
    #[test]
    fn eine_kleinere_kanalzahl_loest_die_sequenzer_zuweisung() {
        let mut m = seq_auf_einem_kanal();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        // Der Kanalfader von Kanal 2 wird absichtlich nicht angefasst. Er startet auf −6
        // dB und ruht dort; ein `DeckGainDb` darauf liesse eine Rampe an, die der
        // Frame-Loop nach dem Abschalten des Kanals nie wieder zieht — dann bliebe
        // `alles_ruht` unten hängen, und zwar aus einem Grund, der mit dem Sequenzer
        // nichts zu tun hat.
        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::B)));
        let vorlauf = rendere_blockweise(&mut m, 24_000, 480);
        let vorher = spitze(&vorlauf[vorlauf.len() - 960..]);
        assert!(
            vorher > 0.05,
            "der Beat muss auf Kanal 2 überhaupt anliegen, Spitze war {vorher}"
        );

        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        let danach = rendere_blockweise(&mut m, 4_800, 480);

        let frames = danach.as_chunks::<KANAELE>().0;
        let mut groesster = 0.0f32;
        for paar in frames.windows(2) {
            let d = (paar[1][0] - paar[0][0]).abs();
            if d > groesster {
                groesster = d;
            }
        }
        println!("Kanalzahl kleiner: vorher {vorher:.4}, größter Sprung {groesster:.4}");
        // Grosszuegiger als bei der reinen Blende: Hier läuft der Sequenzer,
        // und seine Kick hat einen Anschlag.
        //
        // Diese Zahl ist nicht der Beleg.
        assert!(
            groesster < vorher * 0.5,
            "das Wegfallen des Kanals darf nicht springen: {groesster} bei einem Pegel von {vorher}"
        );

        // Und die Zuweisung ist gelöst — beide Felder, nicht nur eines.
        schicke_seq(&mut m, SeqBefehl::Stop);
        let _ = rendere_blockweise(&mut m, 96_000, 480);
        assert_eq!(m.seq_ziel, None, "der Sollwert muss mit dem Kanal gehen");
        assert_eq!(
            m.seq_ziel_kanal, None,
            "und der geführte Kanal ebenso — sonst hält er `alles_ruht` für immer wach"
        );

        // Warum hier nicht `alles_ruht()` steht. Weil die zwei Felder
        // die schärfere Frage sind: Sie sagen, ob die Zuweisung wirklich
        // gelöst ist, und nicht nur, ob gerade zufällig Stille herrscht.
    }

    /// `alles_ruht` kennt die Zuweisung.
    ///
    /// Ein Kanal, den der Sequenzer führt, gilt nicht als ruhend, nur weil
    /// sein Deck keinen Track hat — sonst kürzte `rendere` bei sonstiger
    /// Stille ab und der zugewiesene Beat verstummte.
    ///
    /// Gemessen wird gegen einen Wert, der sich unterscheiden kann: Der
    /// Sequenzer steht dabei still, sonst hält schon `self.sequenzer.ruht()`
    /// das Ergebnis auf `false` und der Test besäge nichts über die Zeile,
    /// die er prüft.
    #[test]
    fn alles_ruht_kennt_das_sequenzer_ziel() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.alles_ruht(),
            "ein frischer Mixer ohne Track und ohne Zuweisung ruht"
        );

        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::A)));
        assert!(
            !m.alles_ruht(),
            "ein anstehender Wechsel darf nicht als Ruhe gelten — sonst              läuft der Frame-Loop nie, der ihn ausführt"
        );

        // Ein paar Blöcke, damit der Loop umstellt und die Blende oben
        // ankommt.
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        assert!(
            !m.alles_ruht(),
            "ein Kanal mit dem Sequenzer darauf darf nicht als ruhend gelten"
        );

        schicke_seq(&mut m, SeqBefehl::Ziel(None));
        assert!(
            !m.alles_ruht(),
            "und solange die Blende noch läuft, erst recht nicht"
        );
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        assert!(m.alles_ruht(), "zurück auf die Summe, zurück in die Ruhe");

        // Und ein Ziel, das ausserhalb der aktiven Kanäle liegt?
        //
        // Es hält den Mixer nicht wach: Die Schleifen zählen `0..aktive_kanaele`, Kanal 2
        // kommt am Ausgang nicht vor.
        schicke_seq(&mut m, SeqBefehl::Ziel(Some(DeckId::B)));
        assert!(
            !m.alles_ruht(),
            "der anstehende Wechsel muss erst ausgeführt werden"
        );
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        assert_eq!(
            m.seq_ziel_kanal, m.seq_ziel,
            "und danach haben beide Felder zusammengefunden"
        );
        assert!(
            m.alles_ruht(),
            "ein Kanal, den die Mischschleife nie betritt, hält nichts wach"
        );

        // Kontrolle zu der Zeile darüber, gegen einen Wert, der sich
        // unterscheiden kann: Läuft der Sequenzer, ist das keine Ruhe.
        // Sein Beat fällt auf die Summe, weil der Zielkanal nicht mitläuft.
        schicke_seq(&mut m, SeqBefehl::Start);
        assert!(!m.alles_ruht(), "ein laufender Sequenzer ist keine Ruhe");
    }

    /// Nach dem Verkleinern findet der Mixer zurück in die Ruhe.
    ///
    /// Ein abgeschalteter Kanal wird nicht mehr gerechnet — die Mischschleife läuft
    /// über `0..aktive_kanaele` —, also kann er nichts zum Ausgang beitragen. Prüfte
    /// `alles_ruht` alle `MAX_KANAELE`, bliebe sein `ruht()` für immer falsch, und die
    /// Ruhe-Abkürzung wäre nach jedem Verkleinern bei laufendem Deck dauerhaft
    /// gesperrt.
    #[test]
    fn verkleinern_findet_zurueck_in_die_ruhe() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));

        // Kanal 3 (Index 2) bekommt echtes Signal. Ein Gleichwert täte es auch, aber ein
        // Sinus ist der Fall, den ein Deck wirklich liefert.
        let d = DeckId::alle()[2];
        assert!(
            m.befehl(AudioBefehl::DeckLade(d, sinus_track(1000.0, 0.4, 96_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(d));
        let _ = rendere_blockweise(&mut m, 4_800, 480);
        assert!(!m.alles_ruht(), "ein laufendes Deck ist keine Ruhe");

        // So, wie der Steuerpfad es tut.
        schicke(&mut m, AudioBefehl::DeckStop(d));
        let verdraengt = m.befehl(AudioBefehl::DeckEntlade(d));
        assert!(verdraengt.is_some(), "der Track kommt zurück");
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));

        // Zwei Sekunden Stille — mehr als jeder Ausklang braucht.
        let _ = rendere_blockweise(&mut m, 96_000, 480);
        assert!(
            m.alles_ruht(),
            "nach dem Verkleinern muss der Mixer in die Ruhe finden"
        );

        // Kontrolle: derselbe Kanal wieder da und wieder am Spielen.
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        assert!(
            m.befehl(AudioBefehl::DeckLade(d, sinus_track(1000.0, 0.4, 96_000)))
                .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckPlay(d));
        let _ = rendere_blockweise(&mut m, 480, 480);
        assert!(
            !m.alles_ruht(),
            "ein wieder eingeschalteter, laufender Kanal ist keine Ruhe"
        );
    }

    /// Die Blende des Isolators hält den Mixer wach, bis sie unten ist.
    ///
    /// Zurück auf neutral fährt zuerst der Bandfaktor auf 1,0 (τ 12 ms), und erst in dem Frame,
    /// in dem er dort ankommt, beginnt die Blende ihren Weg nach 0 (τ 10 ms). Ruhte der Mixer in
    /// diesem Augenblick — alle Bandfaktoren am Ziel, `alles_ruht` ohne die Blende wahr —, bliebe
    /// sie auf halbem Weg stehen, und der nächste Ton ginge durch eine halb eingeblendete Weiche,
    /// obwohl alle Bänder neutral stehen.
    #[test]
    fn die_blende_des_isolators_haelt_den_mixer_wach_bis_sie_unten_ist() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(m.alles_ruht(), "ein frischer Mixer ruht");
        assert_eq!(m.eq_blende[0].wert(), 0.0, "die Vorgabe ist der Bypass");

        // Ein Band ziehen: Bandfaktor und Blende fahren hoch, der Mixer läuft, bis beide oben sind.
        schicke(&mut m, AudioBefehl::DeckEqGain(DeckId::A, Band::Tief, 0.5));
        assert!(!m.alles_ruht(), "der Bandfaktor ist unterwegs");
        let _ = rendere_blockweise(&mut m, 48_000, 480);
        assert!(
            m.alles_ruht(),
            "nach dem Einschwingen ruht der Mixer wieder"
        );
        assert_eq!(
            m.eq_blende[0].wert(),
            1.0,
            "die Weiche liegt ganz im Signal"
        );

        // Zurück auf neutral, in kleinen Blöcken, bis der Bandfaktor genau 1,0 erreicht hat.
        schicke(&mut m, AudioBefehl::DeckEqGain(DeckId::A, Band::Tief, 1.0));
        let mut gerechnet = 0;
        while m.eq_gain[0][Band::Tief.index()].wert() != 1.0 {
            let _ = rendere_blockweise(&mut m, 16, 16);
            gerechnet += 16;
            assert!(gerechnet < 48_000, "der Bandfaktor kommt nicht an");
        }
        assert!(
            m.eq_blende[0].wert() > 0.9,
            "die Blende ist gerade erst losgelaufen: {}",
            m.eq_blende[0].wert()
        );
        assert!(
            !m.alles_ruht(),
            "die Blende läuft noch — der Mixer darf nicht ruhen"
        );

        // Danach läuft sie unter 1e-4, rastet auf 0 ein, und der Mixer ruht.
        let _ = rendere_blockweise(&mut m, 12_000, 480);
        assert!(m.alles_ruht(), "die Blende ist unten, der Mixer ruht");
        assert_eq!(
            m.eq_blende[0].wert(),
            0.0,
            "der Eingang geht wieder bitgleich vorbei"
        );
    }
    use crate::audio::dsp::{Filterart, Modus, abbildung_fuer};

    // `AudioBefehl::art` (commands.rs) nennt dreizehn Befehle „absolut“: Der Sendespeicher darf sie über einer Marke
    // zusammenfassen, es kommt nur der letzte Wert je Schlüssel an. Ein Befehl, der zu Unrecht so heisst, ginge
    // still verloren.

    /// Die drei Busse eines Laufs: Summe (stereo verschachtelt), Cue-Block, Booth-Block.
    type Busse = (Vec<f32>, Vec<f32>, Vec<f32>);

    /// Rendert blockweise (480 Frames) alle drei Busse.
    fn rendere_busse(m: &mut Mixer, frames: usize) -> Busse {
        let block = 480usize;
        let mut aus_alles = Vec::with_capacity(frames * KANAELE);
        let mut cue_alles = Vec::with_capacity(frames * 2);
        let mut booth_alles = Vec::with_capacity(frames * 2);
        let mut puffer = vec![0.0f32; block * KANAELE];
        let mut cue = vec![0.0f32; block * 2];
        let mut booth = vec![0.0f32; block * 2];
        let mut fertig = 0;
        while fertig < frames {
            let jetzt = block.min(frames - fertig);
            let teil = &mut puffer[..jetzt * KANAELE];
            let cue_teil = &mut cue[..jetzt * 2];
            let booth_teil = &mut booth[..jetzt * 2];
            teil.fill(0.0);
            cue_teil.fill(0.0);
            booth_teil.fill(0.0);
            m.rendere_mit_bussen_ereignissen(teil, KANAELE, Some(cue_teil), Some(booth_teil), None);
            aus_alles.extend_from_slice(teil);
            cue_alles.extend_from_slice(cue_teil);
            booth_alles.extend_from_slice(booth_teil);
            fertig += jetzt;
        }
        (aus_alles, cue_alles, booth_alles)
    }

    /// Ob zwei Läufe Bit für Bit gleich sind (`-0.0` und `0.0` zählen als verschieden, `NaN` als gleich zu sich selbst).
    fn busse_bitgleich(a: &Busse, b: &Busse) -> bool {
        let gleich = |x: &[f32], y: &[f32]| {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| p.to_bits() == q.to_bits())
        };
        gleich(&a.0, &b.0) && gleich(&a.1, &b.1) && gleich(&a.2, &b.2)
    }

    /// Der größte Betrag der Differenz zweier Läufe über alle drei Busse, ab Frame `ab`.
    fn busse_abstand(a: &Busse, b: &Busse, ab: usize) -> f32 {
        let abstand = |x: &[f32], y: &[f32], je: usize| {
            x.iter()
                .zip(y)
                .skip(ab * je)
                .fold(0.0f32, |m, (p, q)| m.max((p - q).abs()))
        };
        abstand(&a.0, &b.0, KANAELE)
            .max(abstand(&a.1, &b.1, 2))
            .max(abstand(&a.2, &b.2, 2))
    }

    /// Die Szene, in der jeder der elf Regler hörbar ist: Deck A (440 Hz) und B (660 Hz) laufen, Fader offen,
    /// PFL auf A, Cue- und Booth-Weg an, ein kurzes Echo am Master (20 ms, ohne Rückkopplung — es hat kein langes
    /// Gedächtnis, damit der Send je Kanal etwas zu hören gibt und der Lauf trotzdem nach 20 ms „vergessen“ hat).
    /// Leise, damit Begrenzer und Soft-Clip nichts beitragen.
    fn klassen_szene() -> Mixer {
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        m.booth_einschalten();
        for (d, hz) in [(DeckId::A, 440.0f32), (DeckId::B, 660.0f32)] {
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, sinus_track(hz, 0.15, 40_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
            schicke(&mut m, AudioBefehl::DeckPlay(d));
        }
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        schicke(&mut m, AudioBefehl::CueMix(0.5));
        schicke(
            &mut m,
            AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 1.0,
                zeit_s: 0.02,
                laenge: 0.0,
                daempfung: 0.0,
            },
        );
        m
    }

    /// Die Szene des Mikrofons: Es läuft kein Deck; ein Sinus von 440 Hz (Amplitude 0,2) steht im Ring des
    /// Mithörens, auf die Anlage und den Kopfhörer geschaltet. Der Ring ist vorgefüllt, jeder Aufruf bekommt seinen
    /// eigenen mit denselben Daten.
    fn mikro_szene() -> Mixer {
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(131_072);
        for i in 0..32_000usize {
            let s = 0.2 * (std::f32::consts::TAU * 440.0 * i as f32 / SR).sin();
            assert!(sender.push(s).is_ok() && sender.push(s).is_ok());
        }
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        let alt = m.verbinde_mithoerer(Some(Mithoerring {
            puffer: empfaenger,
            // So viel liegt darin: Mehr würde beim Einschalten verworfen.
            ziel_frames: 32_000,
            stand: Arc::new(crate::audio::eingang::MikroStand::default()),
        }));
        assert!(alt.is_none(), "frisch gebaut hängt noch kein Ring");
        schicke(
            &mut m,
            AudioBefehl::MikroWege {
                anlage: true,
                kopfhoerer: true,
            },
        );
        m
    }

    /// Ein Fall der Klassentabelle: wie die Szene gebaut wird, die Folge (der letzte Wert gilt) und ein anderer
    /// letzter Wert für die Empfindlichkeitsprobe. Beides als Erzeuger: `AudioBefehl` ist nicht `Clone` (er trägt
    /// Besitz), jeder Lauf bekommt seine eigene Folge.
    struct KlassenFall {
        name: &'static str,
        szene: fn() -> Mixer,
        folge: fn() -> Vec<AudioBefehl>,
        anderer_letzter: fn() -> AudioBefehl,
    }

    /// Die elf Fälle — jeder der dreizehn „absoluten“ Befehle außer den zwei Filtern.
    fn klassen_faelle() -> Vec<KlassenFall> {
        vec![
            KlassenFall {
                name: "DeckGainDb",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::DeckGainDb(DeckId::A, -3.0),
                        AudioBefehl::DeckGainDb(DeckId::A, -9.0),
                        AudioBefehl::DeckGainDb(DeckId::A, -6.0),
                    ]
                },
                anderer_letzter: || AudioBefehl::DeckGainDb(DeckId::A, -20.0),
            },
            KlassenFall {
                name: "DeckTrimDb",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::DeckTrimDb(DeckId::A, 2.0),
                        AudioBefehl::DeckTrimDb(DeckId::A, -5.0),
                        AudioBefehl::DeckTrimDb(DeckId::A, 4.0),
                    ]
                },
                anderer_letzter: || AudioBefehl::DeckTrimDb(DeckId::A, -10.0),
            },
            KlassenFall {
                name: "DeckSendGain",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::DeckSendGain(DeckId::A, 0.2),
                        AudioBefehl::DeckSendGain(DeckId::A, 0.9),
                        AudioBefehl::DeckSendGain(DeckId::A, 0.5),
                    ]
                },
                anderer_letzter: || AudioBefehl::DeckSendGain(DeckId::A, 0.0),
            },
            KlassenFall {
                name: "DeckEqGain",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::DeckEqGain(DeckId::A, Band::Mitte, 0.5),
                        AudioBefehl::DeckEqGain(DeckId::A, Band::Mitte, 1.5),
                        AudioBefehl::DeckEqGain(DeckId::A, Band::Mitte, 0.8),
                    ]
                },
                anderer_letzter: || AudioBefehl::DeckEqGain(DeckId::A, Band::Mitte, 0.2),
            },
            KlassenFall {
                name: "Crossfader",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::Crossfader { a: 1.0, b: 0.0 },
                        AudioBefehl::Crossfader { a: 0.3, b: 0.7 },
                        AudioBefehl::Crossfader { a: 0.6, b: 0.4 },
                    ]
                },
                anderer_letzter: || AudioBefehl::Crossfader { a: 0.0, b: 1.0 },
            },
            KlassenFall {
                name: "MasterGainDb",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::MasterGainDb(-3.0),
                        AudioBefehl::MasterGainDb(-9.0),
                        AudioBefehl::MasterGainDb(-6.0),
                    ]
                },
                anderer_letzter: || AudioBefehl::MasterGainDb(-20.0),
            },
            KlassenFall {
                name: "MasterEqGain",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::MasterEqGain(Band::Mitte, 0.5),
                        AudioBefehl::MasterEqGain(Band::Mitte, 1.5),
                        AudioBefehl::MasterEqGain(Band::Mitte, 0.8),
                    ]
                },
                anderer_letzter: || AudioBefehl::MasterEqGain(Band::Mitte, 0.2),
            },
            KlassenFall {
                name: "CueMix",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::CueMix(0.1),
                        AudioBefehl::CueMix(0.9),
                        AudioBefehl::CueMix(0.7),
                    ]
                },
                anderer_letzter: || AudioBefehl::CueMix(0.0),
            },
            KlassenFall {
                name: "CuePegel",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::CuePegel(0.2),
                        AudioBefehl::CuePegel(1.0),
                        AudioBefehl::CuePegel(0.5),
                    ]
                },
                anderer_letzter: || AudioBefehl::CuePegel(0.1),
            },
            KlassenFall {
                name: "BoothPegel",
                szene: klassen_szene,
                folge: || {
                    vec![
                        AudioBefehl::BoothPegel(0.2),
                        AudioBefehl::BoothPegel(1.0),
                        AudioBefehl::BoothPegel(0.5),
                    ]
                },
                anderer_letzter: || AudioBefehl::BoothPegel(0.1),
            },
            KlassenFall {
                name: "MikroGain",
                szene: mikro_szene,
                folge: || {
                    vec![
                        AudioBefehl::MikroGain(0.2),
                        AudioBefehl::MikroGain(1.0),
                        AudioBefehl::MikroGain(0.5),
                    ]
                },
                anderer_letzter: || AudioBefehl::MikroGain(0.1),
            },
        ]
    }

    /// Die Szene eine Weile einschwingen lassen, `befehle` anwenden, rendern.
    fn klassen_lauf(szene: fn() -> Mixer, befehle: Vec<AudioBefehl>, frames: usize) -> Busse {
        let mut m = szene();
        let _ = rendere_busse(&mut m, 4_800);
        for b in befehle {
            schicke(&mut m, b);
        }
        rendere_busse(&mut m, frames)
    }

    /// Dieselbe Folge, über Blöcke verteilt: Wert, ein Block Rendern, nächster Wert … — so, wie sie ankäme, wenn der
    /// Ring sie einzeln auslieferte. Der Bezug (`nur_letzter`) bekommt nur den letzten Wert, zum selben Zeitpunkt wie die
    /// Folge ihren.
    fn klassen_lauf_verteilt(
        szene: fn() -> Mixer,
        mut folge: Vec<AudioBefehl>,
        frames: usize,
        nur_letzter: bool,
    ) -> Busse {
        let mut m = szene();
        let _ = rendere_busse(&mut m, 4_800);
        let letzter = folge.pop().expect("eine Folge hat einen letzten Wert");
        for b in folge {
            if !nur_letzter {
                schicke(&mut m, b);
            }
            let _ = rendere_busse(&mut m, 480);
        }
        schicke(&mut m, letzter);
        rendere_busse(&mut m, frames)
    }

    /// Die elf Befehle der Klassentabelle: Die Folge ergibt denselben Zustand wie ihr letzter Wert allein.
    ///
    /// Zwei Messungen je Befehl:
    /// 1. Zum selben Zeitpunkt (so kommen die Befehle an, die in einem Stau warteten und im selben Block
    ///    ausgeliefert werden): Folge und letzter Wert sind Bit für Bit gleich, vom ersten Frame an, in allen drei
    ///    Bussen.
    #[test]
    fn die_elf_absoluten_befehle_ergeben_mit_der_folge_den_zustand_des_letzten_werts() {
        let mut verfehlt = Vec::new();
        for fall in klassen_faelle() {
            let frames = 24_000;
            // 1. Zum selben Zeitpunkt.
            let folge = klassen_lauf(fall.szene, (fall.folge)(), frames);
            let letzter = klassen_lauf(
                fall.szene,
                vec![(fall.folge)().pop().expect("nicht leer")],
                frames,
            );
            let gleich = busse_bitgleich(&folge, &letzter);
            // 2. Über Blöcke verteilt, nach dem Ende der Rampen.
            let verteilt = klassen_lauf_verteilt(fall.szene, (fall.folge)(), frames, false);
            let bezug = klassen_lauf_verteilt(fall.szene, (fall.folge)(), frames, true);
            let nach_rampe = busse_abstand(&verteilt, &bezug, 12_000);
            // Empfindlichkeitsprobe: ein anderer letzter Wert.
            let mut anders = (fall.folge)();
            *anders.last_mut().expect("nicht leer") = (fall.anderer_letzter)();
            let anderer = klassen_lauf(fall.szene, anders, frames);
            let hoerbar = busse_abstand(&anderer, &letzter, 4_800);
            eprintln!(
                "Klassentabelle {}: selber Zeitpunkt {}, verteilt nach der Rampe {nach_rampe:.2e}, anderer letzter Wert {hoerbar:.4}",
                fall.name,
                if gleich { "bitgleich" } else { "VERSCHIEDEN" }
            );
            if !gleich {
                verfehlt.push(format!(
                    "{}: zum selben Zeitpunkt nicht bitgleich",
                    fall.name
                ));
            }
            if nach_rampe > 1e-6 {
                verfehlt.push(format!(
                    "{}: verteilt nach der Rampe {nach_rampe:.2e} > 1e-6",
                    fall.name
                ));
            }
            if hoerbar <= 1e-3 {
                verfehlt.push(format!(
                    "{}: ein anderer letzter Wert ist nicht zu hören ({hoerbar:.2e}) — der Fall misst nichts",
                    fall.name
                ));
            }
        }
        // Kontrollfall: ein echtes Ereignis. Zwei Sprünge im selben Zug sind nicht der letzte allein.
        let ereignis = |befehle: Vec<AudioBefehl>| klassen_lauf(klassen_szene, befehle, 4_000);
        let zwei = ereignis(vec![
            AudioBefehl::DeckSuche(DeckId::A, 10_000),
            AudioBefehl::DeckSuche(DeckId::A, 25_000),
        ]);
        let eins = ereignis(vec![AudioBefehl::DeckSuche(DeckId::A, 25_000)]);
        assert!(
            !busse_bitgleich(&zwei, &eins),
            "Kontrollfall: Das Maß sieht keinen Unterschied zwischen zwei Sprüngen und dem letzten allein"
        );
        assert!(verfehlt.is_empty(), "Klassentabelle: {verfehlt:?}");
    }

    // ── Der Deck-Filter: Reglerwerte je Klasse zusammenfassen

    /// Die Klasse einer Reglerstellung im Sweep — dieselbe Frage, die `Sweep::stelle` beantwortet (`abbildung_fuer`
    /// mit der Art `Sweep`: Tiefpass links von der Totzone, aus in ihr, Hochpass rechts).
    fn filter_klasse(u: f32) -> Modus {
        abbildung_fuer(Filterart::Sweep, u).0
    }

    /// Je Lauf gleicher Klasse bleiben der erste und der letzte Wert. Der erste, weil der Wert beim Eintritt in
    /// eine Klasse die Eckfrequenz hart setzt (`Sweep::fange_neu_an`); alles dazwischen gleitet nur, und davon
    /// gilt der letzte.
    fn je_klasse_erster_und_letzter(werte: &[f32]) -> Vec<f32> {
        let mut aus = Vec::new();
        let mut i = 0;
        while i < werte.len() {
            let klasse = filter_klasse(werte[i]);
            let mut j = i;
            while j + 1 < werte.len() && filter_klasse(werte[j + 1]) == klasse {
                j += 1;
            }
            aus.push(werte[i]);
            if j > i {
                aus.push(werte[j]);
            }
            i = j + 1;
        }
        aus
    }

    /// Ein Deck mit einem Sinus von 1 kHz (Amplitude 0,2), Filter im Tiefpass (u = −0,5) und eingeschwungen: Der Filter
    /// ist wirksam (Blende 1), wenn die Folge kommt — der Fall, in dem ein Klassenwechsel hörbar wird.
    fn filter_szene() -> (Mixer, f32) {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        assert!(
            m.befehl(AudioBefehl::DeckLade(
                DeckId::A,
                sinus_track(1_000.0, 0.2, 60_000)
            ))
            .is_none()
        );
        schicke(&mut m, AudioBefehl::DeckGainDb(DeckId::A, 0.0));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        schicke(
            &mut m,
            AudioBefehl::DeckFilter(DeckId::A, -0.5, crate::audio::dsp::Q_NEUTRAL),
        );
        let warm = rendere_blockweise(&mut m, 9_600, 480);
        let letzter = warm[warm.len() - KANAELE];
        (m, letzter)
    }

    /// Wendet die Reglerwerte des Filters an — alle zum selben Zeitpunkt (`verteilt = false`) oder je einen vor jedem
    /// Block (`true`) — und gibt den linken Kanal ab dem letzten Frame vor den Befehlen zurück (der Sprung über die
    /// Kante gehört ins Fenster) und die nächsten 9 600 Frames dahinter.
    fn filter_lauf(werte: &[f32], verteilt: bool) -> Vec<f32> {
        let (mut m, davor) = filter_szene();
        let q = crate::audio::dsp::Q_NEUTRAL;
        let mut links = vec![davor];
        let mut nimm = |m: &mut Mixer, frames: usize| {
            links.extend(
                rendere_blockweise(m, frames, 480)
                    .as_chunks::<KANAELE>()
                    .0
                    .iter()
                    .map(|f| f[0]),
            );
        };
        if verteilt {
            for u in werte {
                schicke(&mut m, AudioBefehl::DeckFilter(DeckId::A, *u, q));
                nimm(&mut m, 480);
            }
            nimm(&mut m, 9_600 - 480 * werte.len());
        } else {
            for u in werte {
                schicke(&mut m, AudioBefehl::DeckFilter(DeckId::A, *u, q));
            }
            nimm(&mut m, 9_600);
        }
        links
    }

    /// Dürfen die Reglerwerte des Filters zusammengefasst werden?
    ///
    /// 1. Innerhalb einer Klasse ist der letzte Wert genau. Drei Werte im Tiefpass: Folge und letzter Wert allein
    ///    sind Bit für Bit gleich — `Sweep::stelle` setzt dort nur Ziele von Gleitern.
    #[test]
    fn die_filter_duerfen_mit_der_regel_erster_und_letzter_je_klasse_zurueckkommen() {
        // 1. Innerhalb einer Klasse.
        let tief = [-0.40f32, -0.30, -0.20];
        let ganz = filter_lauf(&tief, false);
        let letzter = filter_lauf(&tief[tief.len() - 1..], false);
        assert!(
            ganz.iter()
                .zip(&letzter)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "im Tiefpass ist der letzte Wert allein nicht der Zustand der Folge"
        );

        // 2. und 3. Der Zug über die Mitte.
        let zug = [
            -0.40f32, -0.35, -0.30, -0.25, -0.20, -0.10, 0.0, 0.01, 0.10, 0.15, 0.20, 0.25, 0.30,
        ];
        let b_plus = je_klasse_erster_und_letzter(&zug);
        assert_eq!(
            b_plus,
            vec![-0.40, -0.10, 0.0, 0.01, 0.10, 0.30],
            "die Regel: erster und letzter je Lauf gleicher Klasse"
        );
        let ganz = filter_lauf(&zug, false);
        let gekuerzt = filter_lauf(&b_plus, false);
        let naiv = filter_lauf(&zug[zug.len() - 1..], false);
        let abstand = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .fold(0.0f32, |m, (x, y)| m.max((x - y).abs()))
        };
        assert!(
            ganz.iter()
                .zip(&gekuerzt)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "Der verdichtete Weg ist nicht bitgleich zur ganzen Folge (Abstand {:.2e})",
            abstand(&ganz, &gekuerzt)
        );
        let naiv_abstand = abstand(&ganz, &naiv);
        assert!(
            naiv_abstand > 1e-6,
            "der letzte Wert allein müsste sich von der Folge unterscheiden (Eintritt in die Klasse): {naiv_abstand:.2e}"
        );

        // 4. Verteilt: der größte Sprung des Ausgangs.
        let sprung = |v: &[f32]| {
            v.windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let v_ganz = filter_lauf(&zug, true);
        let v_b = filter_lauf(&b_plus, true);
        let v_naiv = filter_lauf(&zug[zug.len() - 1..], true);
        eprintln!(
            "Filter verteilt: größter Sprung — ganze Folge {:.4}, verdichteter Weg {:.4}, letzter Wert allein {:.4}; zum selben Zeitpunkt: Folge {:.4}, letzter allein {:.4}; Abstand Folge/letzter {naiv_abstand:.4}",
            sprung(&v_ganz),
            sprung(&v_b),
            sprung(&v_naiv),
            sprung(&ganz),
            sprung(&naiv)
        );
    }

    /// Die Szene: sechzehn Kanäle, jeder mit seinem Track. A, B und C spielen (C mit Insert-Echo); D bis P stehen, jeder mit
    /// einem Zustand, der nicht neutral ist (EQ, Filter, Trim, Fader, Send, PFL) — so geht ein Ausklang nicht verloren, und
    /// ein Zustand, der im Stand zu Ende rampen muss, ist da.
    fn stehende_szene() -> Mixer {
        let kanal = |n: u8| DeckId::neu(n).expect("Kanal");
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        m.booth_einschalten();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
        for (k, d) in DeckId::alle().into_iter().enumerate() {
            let hz = 220.0 + 40.0 * k as f32;
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, sinus_track(hz, 0.05, 96_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
        }
        schicke(&mut m, AudioBefehl::DeckEqGain(kanal(3), Band::Mitte, 0.5));
        schicke(
            &mut m,
            AudioBefehl::DeckFilter(kanal(4), -0.4, crate::audio::dsp::Q_NEUTRAL),
        );
        schicke(&mut m, AudioBefehl::DeckTrimDb(kanal(5), 3.0));
        schicke(&mut m, AudioBefehl::DeckGainDb(kanal(6), -6.0));
        schicke(&mut m, AudioBefehl::Pfl(kanal(3), true));
        schicke(&mut m, AudioBefehl::Pfl(kanal(7), true));
        schicke(&mut m, AudioBefehl::DeckSendGain(kanal(8), 0.5));
        schicke(
            &mut m,
            AudioBefehl::KanalEffektSetzen {
                deck: kanal(2),
                typ: Effekttyp::Echo,
                anteil: 0.5,
                zeit_s: 0.1,
                laenge: 0.4,
                daempfung: 0.2,
                umgangen: false,
            },
        );
        schicke(
            &mut m,
            AudioBefehl::EffektSetzen {
                typ: Effekttyp::Hall,
                send: 0.3,
                zeit_s: 0.25,
                laenge: 0.5,
                daempfung: 0.3,
            },
        );
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        schicke(&mut m, AudioBefehl::CueMix(0.0));
        for d in [DeckId::A, DeckId::B, kanal(2)] {
            schicke(&mut m, AudioBefehl::DeckPlay(d));
        }
        m
    }

    /// Spielt die Szene sieben Sekunden ab (700 Blöcke zu 480 Frames) und gibt die drei Busse und die Zahl der übersprungenen
    /// Kanalblöcke zurück. `aus` schaltet das Überspringen ab (der Bezug), `ohne` lässt Bedingungen weg.
    fn stehende_lauf(aus: bool, ohne: u8) -> (Busse, u64) {
        let kanal = |n: u8| DeckId::neu(n).expect("Kanal");
        let mut m = stehende_szene();
        m.ueberspringen_aus = aus;
        m.ueberspringen_ohne = ohne;
        let (mut summe, mut cue, mut booth) = (Vec::new(), Vec::new(), Vec::new());
        for block in 0..700 {
            match block {
                20 => schicke(&mut m, AudioBefehl::DeckPause(kanal(2))),
                60 => schicke(&mut m, AudioBefehl::DeckGainDb(kanal(10), -20.0)),
                80 => schicke(&mut m, AudioBefehl::DeckPlay(kanal(10))),
                120 => schicke(&mut m, AudioBefehl::DeckPlay(kanal(3))),
                _ => {}
            }
            let (s, c, b) = rendere_busse(&mut m, 480);
            summe.extend(s);
            cue.extend(c);
            booth.extend(b);
        }
        ((summe, cue, booth), m.uebersprungen)
    }

    /// Das Überspringen ändert nichts Hörbares — und jede seiner Bedingungen wird gebraucht.
    ///
    /// Gleich bis 1e-5 in allen drei Bussen (−100 dBFS): Die Ruhe eines Isolators liegt bei Zuständen unter 1e-6 (`Svf::ist_still`,
    /// −120 dBFS, dieselbe Schwelle wie bei `alles_ruht`), und sein Rest klingt als einige 1e-6 aus, den das Überspringen weglässt.
    /// Im Lauf liegen die Fälle, an denen ein Überspringen etwas wegnehmen könnte.
    #[test]
    fn stehende_kanaele_werden_uebersprungen_ohne_dass_etwas_hoerbar_fehlt() {
        let (bezug, nie) = stehende_lauf(true, 0);
        assert_eq!(
            nie, 0,
            "mit abgeschaltetem Überspringen darf nichts übersprungen werden"
        );
        let (lauf, uebersprungen) = stehende_lauf(false, 0);
        let abstand = busse_abstand(&lauf, &bezug, 0);
        let rms = |v: &[f32]| (v.iter().map(|x| x * x).sum::<f32>() / v.len() as f32).sqrt();
        eprintln!(
            "Stehende Kanäle: {uebersprungen} Kanalblöcke übersprungen, größter Abstand zum Bezug {abstand:.2e} (Summe {:.4} RMS, bitgleich: {})",
            rms(&bezug.0),
            busse_bitgleich(&lauf, &bezug)
        );
        assert!(
            rms(&bezug.0) > 0.01 && rms(&bezug.1) > 0.0001,
            "die Szene klingt nicht: Summe {} RMS, Cue {}",
            rms(&bezug.0),
            rms(&bezug.1)
        );
        assert!(
            uebersprungen >= 5_000,
            "es wurde kaum übersprungen: {uebersprungen} Kanalblöcke"
        );
        assert!(
            abstand <= 1e-5,
            "das Überspringen ändert etwas Hörbares (Abstand {abstand:.2e})"
        );
        for (bit, was) in [
            (1u8, "ohne die Frage nach dem Deck"),
            (2, "ohne die Frage nach dem Insert-Slot"),
            (4, "ohne die Frage nach den Rampen"),
        ] {
            let (mutant, _) = stehende_lauf(false, bit);
            let a = busse_abstand(&mutant, &bezug, 0);
            eprintln!("Stehende Kanäle, Mutante {was}: Abstand {a:.2e}");
            assert!(
                a > 1e-4,
                "die Abnahme sieht die Mutante {was} nicht (Abstand {a:.2e})"
            );
        }
    }

    /// Was ein stehender Kanal im Callback kostet — gemeldet, nicht geprüft (eine Wanduhr ist kein Beleg und ein Test auf
    /// eine Zeit wäre nicht deterministisch): sechzehn geladene, stehende Decks, 1 000 Blöcke zu 480 Frames, ohne und mit
    /// Überspringen, je der Median aus fünf Läufen.
    #[test]
    fn die_kosten_eines_stehenden_kanals_werden_gemeldet() {
        let lauf = |aus: bool| -> f64 {
            let mut m = Mixer::neu(SR);
            schicke(&mut m, AudioBefehl::KanaeleSetzen(MAX_KANAELE as u8));
            for d in DeckId::alle() {
                assert!(
                    m.befehl(AudioBefehl::DeckLade(d, sinuston(0.05, 48_000)))
                        .is_none()
                );
                schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
            }
            m.ueberspringen_aus = aus;
            let mut puffer = vec![0.0f32; 480 * KANAELE];
            for _ in 0..200 {
                m.rendere(&mut puffer, KANAELE);
            }
            let t = std::time::Instant::now();
            for _ in 0..1_000 {
                m.rendere(&mut puffer, KANAELE);
            }
            t.elapsed().as_secs_f64() * 1e6 / 1_000.0
        };
        let median = |aus: bool| {
            let mut v: Vec<f64> = (0..5).map(|_| lauf(aus)).collect();
            v.sort_by(f64::total_cmp);
            v[2]
        };
        let (vorher, nachher) = (median(true), median(false));
        eprintln!(
            "Stehende Kanäle (16 geladen, nichts spielt): {vorher:.1} µs je Block ohne Überspringen, {nachher:.1} µs mit; je stehendem Kanal und Frame {:.1} ns gegen {:.1} ns (Testbau, optimiert; Periode 10 000 µs bei 480 Frames)",
            vorher * 1e3 / (16.0 * 480.0),
            nachher * 1e3 / (16.0 * 480.0)
        );
    }

    /// Der größte Betrag der Differenz zweier Läufe gleicher Länge.
    fn lauf_abstand(a: &[f32], b: &[f32]) -> f32 {
        assert_eq!(a.len(), b.len(), "zwei Läufe gleicher Länge");
        a.iter()
            .zip(b)
            .fold(0.0f32, |m, (p, q)| m.max((p - q).abs()))
    }

    /// Der größte Sprung der linken Seite zwischen zwei Nachbarframes — Blockgrenzen eingeschlossen.
    fn groesster_sprung_links(summe: &[f32]) -> f32 {
        let links: Vec<f32> = summe
            .as_chunks::<KANAELE>()
            .0
            .iter()
            .map(|f| f[0])
            .collect();
        links
            .windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    }

    fn lauf_fnv(summe: &[f32]) -> u64 {
        summe.iter().fold(0xcbf2_9ce4_8422_2325u64, |h, x| {
            (h ^ u64::from(x.to_bits())).wrapping_mul(0x0000_0100_0000_01b3)
        })
    }

    /// Die Szene des Quellenwechsels: vier Kanäle, auf jedem ein Track, keiner spielt, alle Fader auf 0 dB. Das Muster des
    /// Sequenzers (eine Kick auf jedem Viertel) steht, gestartet ist er nicht — erst schwingen die Kanäle ein, dann
    /// startet der Beat.
    fn seq_stehend_szene() -> Mixer {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(4));
        for (k, d) in DeckId::alle().into_iter().take(4).enumerate() {
            assert!(
                m.befehl(AudioBefehl::DeckLade(
                    d,
                    sinus_track(220.0 + 40.0 * k as f32, 0.05, 96_000)
                ))
                .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
        }
        for schritt in [0u8, 4, 8, 12] {
            schicke_seq(
                &mut m,
                SeqBefehl::Schritt(crate::audio::Stimme::Kick, schritt, true),
            );
        }
        schicke_seq(&mut m, SeqBefehl::GainDb(0.0));
        m
    }

    /// Ein Lauf des Quellenwechsels: Der Beat startet auf der Summe, dann wechselt sein Ziel alle 300 ms durch Kanäle und
    /// Summe — A, B, keiner, D, A, keiner, C, B, keiner. Rückgabe: die Summe (links und rechts verschachtelt) und die Zahl
    /// der übersprungenen Kanalblöcke. `block` ist die Blockgröße des Geräts: Es kommt auf die Lage des Wechsels im Block
    /// an.
    fn seq_wechsel_lauf(aus: bool, ohne: u8, block: usize) -> (Vec<f32>, u64) {
        let kanal = |n: u8| DeckId::neu(n).expect("Kanal");
        let mut m = seq_stehend_szene();
        m.ueberspringen_aus = aus;
        m.ueberspringen_ohne = ohne;
        let mut summe = rendere_blockweise(&mut m, 24_000, 480);
        if !aus {
            assert_eq!(
                m.stehende_kanaele(),
                0b1111,
                "Vorbedingung: alle vier Kanäle stehen und sind eingeschwungen"
            );
        }
        schicke_seq(&mut m, SeqBefehl::Start);
        let ziele = [
            Some(kanal(0)),
            Some(kanal(1)),
            None,
            Some(kanal(3)),
            Some(kanal(0)),
            None,
            Some(kanal(2)),
            Some(kanal(1)),
            None,
        ];
        let abstand = (14_400 / block).max(1);
        for nummer in 0..ziele.len() * abstand + 8 {
            if nummer.is_multiple_of(abstand) && nummer / abstand < ziele.len() {
                schicke_seq(&mut m, SeqBefehl::Ziel(ziele[nummer / abstand]));
            }
            summe.extend(rendere_blockweise(&mut m, block, block));
        }
        (summe, m.uebersprungen)
    }

    /// `kanal_steht` muss auch `seq_ziel` fragen: Der Befehl setzt `seq_ziel`, und `seq_ziel_kanal` — den Kanal, den die
    /// Blende gerade führt — zieht erst der Frame-Loop nach, nach der Maske. Bezug ist derselbe Lauf ohne Überspringen:
    /// gleich bis 1e-5 und kein größerer Sprung.
    #[test]
    fn ein_zielwechsel_des_sequenzers_trifft_den_stehenden_kanal_wach() {
        let mut fehler = Vec::new();
        for block in [128usize, 480, 1024] {
            let (bezug, nie) = seq_wechsel_lauf(true, 0, block);
            assert_eq!(nie, 0, "ohne Überspringen darf nichts übersprungen werden");
            assert!(
                rms(&bezug) > 0.01,
                "Kontrolle: der Beat klingt nicht (RMS {})",
                rms(&bezug)
            );
            let (lauf, uebersprungen) = seq_wechsel_lauf(false, 0, block);
            let abstand = lauf_abstand(&lauf, &bezug);
            let (sprung, sprung_bezug) = (
                groesster_sprung_links(&lauf),
                groesster_sprung_links(&bezug),
            );
            eprintln!(
                "Sequenzerziel, Block {block}: Abstand zum Bezug {abstand:.2e}, größter Sprung {sprung:.4} gegen {sprung_bezug:.4} ohne Überspringen, {uebersprungen} Kanalblöcke übersprungen"
            );
            if uebersprungen < 200 {
                fehler.push(format!(
                    "Block {block}: es wurde kaum übersprungen ({uebersprungen}) — der Test misst nichts"
                ));
            }
            if abstand > 1e-5 {
                fehler.push(format!(
                    "Block {block}: Abstand zum Lauf ohne Überspringen {abstand:.2e}"
                ));
            }
            if sprung > sprung_bezug * 1.01 + 1e-6 {
                fehler.push(format!(
                    "Block {block}: größter Sprung {sprung:.4} gegen {sprung_bezug:.4} ohne Überspringen"
                ));
            }
        }
        assert!(fehler.is_empty(), "{}", fehler.join("; "));

        let (bezug, _) = seq_wechsel_lauf(true, 0, 480);
        let (mutant, _) = seq_wechsel_lauf(false, 8, 480);
        let a = lauf_abstand(&mutant, &bezug);
        eprintln!("Sequenzerziel, Mutante ohne die Frage nach dem Sollwert: Abstand {a:.2e}");
        assert!(
            a > 1e-2,
            "die Abnahme sieht die Mutante nicht (Abstand {a:.2e})"
        );

        // Der Kontrollfall: ohne Sequenzer ändert die Zeile kein Bit.
        let (ohne_zeile, _) = stehende_lauf(false, 8);
        let (mit_zeile, _) = stehende_lauf(false, 0);
        eprintln!(
            "Sequenzerziel, Kontrollfall ohne Sequenzer: FNV-1a der Summe {:016x} (ohne die Frage nach dem Sollwert {:016x}), bitgleich: {}",
            lauf_fnv(&mit_zeile.0),
            lauf_fnv(&ohne_zeile.0),
            busse_bitgleich(&mit_zeile, &ohne_zeile)
        );
        assert!(
            busse_bitgleich(&mit_zeile, &ohne_zeile),
            "ohne Sequenzer darf die Frage nach dem Sollwert kein Bit ändern"
        );
    }

    fn isolatoren_ohne_blendenfrage(m: &mut Mixer) {
        for iso in m.eq.iter_mut().flatten() {
            iso.ruht_ohne_blende = true;
        }
    }

    /// Ein Lauf mit Trennwechsel im Stand: Kanal A steht, eingeschwungen, mit einem Band nicht auf neutral (nur dann geht
    /// sein Eingang durch die Weiche, und nur dann hört man ihre Überblendung). Im Stand wechseln seine Trennfrequenzen
    /// (`trennung`), zehn Blöcke später startet das Deck. Rückgabe: die Summe und die Zahl der übersprungenen Kanalblöcke.
    fn trennung_im_stand_lauf(aus: bool, trennung: bool, ohne_blende: bool) -> (Vec<f32>, u64) {
        let mut m = Mixer::neu(SR);
        if ohne_blende {
            isolatoren_ohne_blendenfrage(&mut m);
        }
        schicke(&mut m, AudioBefehl::KanaeleSetzen(2));
        for (d, hz) in [(DeckId::A, 200.0f32), (DeckId::B, 330.0)] {
            assert!(
                m.befehl(AudioBefehl::DeckLade(d, sinus_track(hz, 0.3, 96_000)))
                    .is_none()
            );
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
        }
        schicke(&mut m, AudioBefehl::DeckEqGain(DeckId::A, Band::Mitte, 0.5));
        m.ueberspringen_aus = aus;
        let mut summe = rendere_blockweise(&mut m, 24_000, 480);
        if trennung {
            schicke(
                &mut m,
                AudioBefehl::DeckEqTrennung(DeckId::A, 120.0, 6000.0),
            );
        }
        summe.extend(rendere_blockweise(&mut m, 4_800, 480));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        summe.extend(rendere_blockweise(&mut m, 9_600, 480));
        (summe, m.uebersprungen)
    }

    /// `Isolator::ruht` muss die eigene Überblendung (`blendet`) mitfragen. `DeckEqTrennung` setzt sie auf null und fährt sie nur
    /// in `schritt()` — auf einem stehenden Kanal, den das Überspringen nicht betritt, bliebe sie sonst eingefroren und liefe erst
    /// nach dem nächsten Play. Bei nicht neutralem EQ klänge der Anlauf dann anders als ohne Überspringen.
    #[test]
    fn eine_trennung_im_stand_blendet_aus_bevor_das_deck_startet() {
        let (bezug, nie) = trennung_im_stand_lauf(true, true, false);
        assert_eq!(nie, 0, "ohne Überspringen darf nichts übersprungen werden");
        let (lauf, uebersprungen) = trennung_im_stand_lauf(false, true, false);
        let abstand = lauf_abstand(&lauf, &bezug);
        eprintln!(
            "Isolatorblende: Abstand zum Bezug {abstand:.2e} ({uebersprungen} Kanalblöcke übersprungen)"
        );
        assert!(
            uebersprungen >= 100,
            "es wurde kaum übersprungen ({uebersprungen}) — der Test misst nichts"
        );
        assert!(
            abstand <= 1e-5,
            "die Überblendung der Trennung friert im Stand ein (Abstand {abstand:.2e})"
        );

        // Kontrolle: Der Wechsel der Trennung ist am Anlauf zu hören — sonst bestünde der Vergleich oben auch ohne Blende.
        let (ohne_wechsel, _) = trennung_im_stand_lauf(true, false, false);
        let wirkung = lauf_abstand(&bezug, &ohne_wechsel);
        eprintln!(
            "Isolatorblende: der Wechsel 250/2500 -> 120/6000 ändert den Anlauf um {wirkung:.2e}"
        );
        assert!(
            wirkung > 1e-3,
            "der Wechsel ist nicht zu hören: {wirkung:.2e}"
        );

        let (mutant, _) = trennung_im_stand_lauf(false, true, true);
        let a = lauf_abstand(&mutant, &bezug);
        eprintln!("Isolatorblende, Mutante ohne die Frage nach der Überblendung: Abstand {a:.2e}");
        assert!(
            a > 1e-3,
            "die Abnahme sieht die Mutante nicht (Abstand {a:.2e})"
        );

        // Der Kontrollfall: ohne Wechsel der Trennung ändert das Überspringen nichts.
        let (kein_wechsel, _) = trennung_im_stand_lauf(false, false, false);
        eprintln!(
            "Isolatorblende, Kontrollfall ohne Wechsel: FNV-1a der Summe {:016x}",
            lauf_fnv(&kein_wechsel)
        );
        let kontrolle = lauf_abstand(&kein_wechsel, &ohne_wechsel);
        assert!(
            kontrolle <= 1e-5,
            "ohne Wechsel der Trennung ändert das Überspringen etwas (Abstand {kontrolle:.2e})"
        );
    }

    /// Ein Mixer ohne Deck ruht; nach einem Wechsel der Trennfrequenzen läuft die Überblendung, und bis sie unten ist,
    /// ruht er nicht — danach wieder.
    #[test]
    fn eine_trennung_im_stand_haelt_den_mixer_wach_bis_die_blende_unten_ist() {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(1));
        let _ = rendere_blockweise(&mut m, 48_000, 480);
        // Kontrolle zuerst: ohne den Wechsel ruht der Mixer — sonst misst der Test nichts.
        assert!(
            m.alles_ruht(),
            "Kontrolle: der Mixer ruht, bevor die Trennung wechselt"
        );
        schicke(
            &mut m,
            AudioBefehl::DeckEqTrennung(DeckId::A, 120.0, 6000.0),
        );
        assert!(
            !m.alles_ruht(),
            "die Überblendung der Trennung läuft — der Mixer darf nicht ruhen"
        );
        let _ = rendere_blockweise(&mut m, 12_000, 480);
        assert!(
            m.alles_ruht(),
            "die Überblendung ist unten (nach 0,25 s) — der Mixer ruht wieder"
        );

        let mut mutant = Mixer::neu(SR);
        isolatoren_ohne_blendenfrage(&mut mutant);
        schicke(&mut mutant, AudioBefehl::KanaeleSetzen(1));
        let _ = rendere_blockweise(&mut mutant, 48_000, 480);
        schicke(
            &mut mutant,
            AudioBefehl::DeckEqTrennung(DeckId::A, 120.0, 6000.0),
        );
        assert!(
            mutant.alles_ruht(),
            "die Mutante ohne die Frage nach der Überblendung muss direkt nach dem Befehl ruhen"
        );
    }

    /// Ein kleiner, deterministischer Würfel (xorshift64*): feste Seeds, keine Wanduhr, keine Abhängigkeit.
    struct Wuerfel(u64);

    impl Wuerfel {
        fn neu(seed: u64) -> Self {
            Self(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
        }

        /// Eine Zahl in `0..n`.
        fn bis(&mut self, n: usize) -> usize {
            let mut x = self.0;
            x ^= x >> 12;
            x ^= x << 25;
            x ^= x >> 27;
            self.0 = x;
            (x.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % n
        }
    }

    /// Ein Zufallsbefehl an einen der vier Kanäle. Mit Sequenzer kommen sein Ziel, Start und Stopp dazu.
    fn zufallsbefehl(m: &mut Mixer, w: &mut Wuerfel, mit_sequenzer: bool) {
        let k = DeckId::neu(w.bis(4) as u8).expect("Kanal");
        match w.bis(if mit_sequenzer { 13 } else { 11 }) {
            0 => schicke(m, AudioBefehl::DeckPlay(k)),
            1 => schicke(m, AudioBefehl::DeckPause(k)),
            2 => schicke(m, AudioBefehl::DeckStop(k)),
            3 => {
                let db = [-20.0f32, -6.0, 0.0][w.bis(3)];
                schicke(m, AudioBefehl::DeckGainDb(k, db));
            }
            4 => {
                let band = Band::alle()[w.bis(3)];
                let faktor = [0.0f32, 0.5, 1.0, 1.5][w.bis(4)];
                schicke(m, AudioBefehl::DeckEqGain(k, band, faktor));
            }
            5 => {
                let (tief, hoch) =
                    [(120.0f32, 6000.0f32), (250.0, 2500.0), (400.0, 1800.0)][w.bis(3)];
                schicke(m, AudioBefehl::DeckEqTrennung(k, tief, hoch));
            }
            6 => {
                let stellung = [-0.4f32, 0.0, 0.4][w.bis(3)];
                schicke(
                    m,
                    AudioBefehl::DeckFilter(k, stellung, crate::audio::dsp::Q_NEUTRAL),
                );
            }
            7 => {
                let db = [-6.0f32, 0.0, 3.0][w.bis(3)];
                schicke(m, AudioBefehl::DeckTrimDb(k, db));
            }
            8 => schicke(m, AudioBefehl::Pfl(k, w.bis(2) == 1)),
            9 => {
                let send = [0.0f32, 0.5, 1.0][w.bis(3)];
                schicke(m, AudioBefehl::DeckSendGain(k, send));
            }
            10 => schicke(m, AudioBefehl::DeckSuche(k, 1_000 * w.bis(40) as u64)),
            11 => {
                let ziel = if w.bis(4) == 0 { None } else { Some(k) };
                schicke_seq(m, SeqBefehl::Ziel(ziel));
            }
            _ => schicke_seq(
                m,
                if w.bis(2) == 0 {
                    SeqBefehl::Stop
                } else {
                    SeqBefehl::Start
                },
            ),
        }
    }

    /// Ein Zufallslauf: Die vier Kanäle schwingen ein, dann kommen vierzig Gruppen aus einem bis drei Befehlen, je gefolgt von
    /// einem bis sechs Blöcken (Blockgröße 128, 480 oder 1024, je Seed gewürfelt). Dieselbe Folge für denselben Seed.
    fn zufalls_lauf(seed: u64, mit_sequenzer: bool, aus: bool, ohne: u8) -> Vec<f32> {
        let mut w = Wuerfel::neu(seed);
        let block = [128usize, 480, 1024][w.bis(3)];
        let mut m = seq_stehend_szene();
        m.ueberspringen_aus = aus;
        m.ueberspringen_ohne = ohne & 15;
        if ohne & 16 != 0 {
            isolatoren_ohne_blendenfrage(&mut m);
        }
        let mut summe = rendere_blockweise(&mut m, 24_000, 480);
        if mit_sequenzer {
            schicke_seq(&mut m, SeqBefehl::Start);
        }
        for _ in 0..40 {
            for _ in 0..=w.bis(3) {
                zufallsbefehl(&mut m, &mut w, mit_sequenzer);
            }
            let bloecke = 1 + w.bis(6);
            summe.extend(rendere_blockweise(&mut m, bloecke * block, block));
        }
        summe
    }

    /// Der Wächter gegen den nächsten vergessenen Zustand: Zufallsbefehle mit und ohne Sequenzer, das Überspringen an gegen
    /// aus, gleich bis 1e-5. Die geraden Seeds laufen mit Sequenzer, die ungeraden ohne; 64 feste Seeds, jeder mit seinem
    /// eigenen Befehlsstrom und seiner Blockgröße.
    #[test]
    fn zufallsbefehle_aendern_durch_das_ueberspringen_nichts_hoerbares() {
        const SEEDS: u64 = 64;
        let start = std::time::Instant::now();
        let mut abweichend = Vec::new();
        let mut groesster = 0.0f32;
        let mut klingend = 0u64;
        for seed in 0..SEEDS {
            let mit_sequenzer = seed.is_multiple_of(2);
            let bezug = zufalls_lauf(seed, mit_sequenzer, true, 0);
            if bezug.iter().any(|x| x.abs() > 0.001) {
                klingend += 1;
            }
            let lauf = zufalls_lauf(seed, mit_sequenzer, false, 0);
            let abstand = lauf_abstand(&lauf, &bezug);
            groesster = groesster.max(abstand);
            if abstand > 1e-5 {
                abweichend.push((seed, mit_sequenzer, abstand));
            }
        }
        eprintln!(
            "Zufallsbefehle: {} von {SEEDS} Seeds weichen ab, größter Abstand {groesster:.2e}, {klingend} Bezüge klingen; erste: {:?} (die Läufe bis hierher: {:.1} s Wanduhr, nur gemeldet)",
            abweichend.len(),
            abweichend.iter().take(5).collect::<Vec<_>>(),
            start.elapsed().as_secs_f64()
        );
        // Kontrolle zuerst: Ein Bezug, der stumm ist, bestünde jeden Vergleich.
        assert!(
            klingend >= SEEDS * 3 / 4,
            "nur {klingend} von {SEEDS} Bezügen klingen — der Test misst nichts"
        );
        assert!(
            abweichend.is_empty(),
            "{} von {SEEDS} Seeds weichen ab, größter Abstand {groesster:.2e}; erste (Seed, mit Sequenzer, Abstand): {:?}",
            abweichend.len(),
            abweichend.iter().take(5).collect::<Vec<_>>()
        );

        // Die Kontrolle: ohne die Frage nach dem Sollwert findet der Zufallstest die Lücke.
        let gefunden = (0..SEEDS)
            .step_by(2)
            .filter(|&seed| {
                let bezug = zufalls_lauf(seed, true, true, 0);
                lauf_abstand(&zufalls_lauf(seed, true, false, 8), &bezug) > 1e-3
            })
            .count();
        eprintln!(
            "Zufallsbefehle, Mutante ohne die Frage nach dem Sollwert: {gefunden} von {} Seeds mit Sequenzer weichen ab",
            SEEDS / 2
        );
        assert!(
            gefunden > 0,
            "der Zufallstest sieht die Lücke des Sequenzerziels nicht"
        );

        // Die zweite Kontrolle, nur gemeldet: ohne die Frage nach der Überblendung des Isolators (Bit 16), bei den Seeds ohne
        // Sequenzer. Wie viele Seeds die Lücke finden, hängt an der Befehlsfolge — darum eine Zahl und keine Zusicherung.
        let blende = (1..SEEDS)
            .step_by(2)
            .filter(|&seed| {
                let bezug = zufalls_lauf(seed, false, true, 0);
                lauf_abstand(&zufalls_lauf(seed, false, false, 16), &bezug) > 1e-3
            })
            .count();
        eprintln!(
            "Zufallsbefehle, Mutante ohne die Frage nach der Überblendung des Isolators: {blende} von {} Seeds ohne Sequenzer weichen ab",
            SEEDS / 2
        );
    }

    /// Ein Stereoton mit eigener Abtastrate: Das Deck reicht ihn bei 48 kHz durch oder liest ihn über den Wandler.
    fn ton_mit_rate(hz: f32, amplitude: f32, frames: usize, rate: u32) -> GeteilterTrack {
        let mut daten = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let x = amplitude * (std::f32::consts::TAU * hz * n as f32 / rate as f32).sin();
            daten.push(x);
            daten.push(x * 0.8);
        }
        Arc::new(TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            2,
            rate,
            frames,
        ))
    }

    /// Die Szene des Blockwegs: sechs Kanäle mit Quellen in 48, 44,1 und 96 kHz (durchgereicht und gewandelt), alle
    /// spielen, drei mit Schleife; Cue und Booth an, PFL auf zwei Kanälen, ein Hall am Master mit Send — damit auch die
    /// Summanden des Effekt-Busses und des Cue hörbar werden.
    fn kanalblock_szene() -> Mixer {
        let mut m = Mixer::neu(SR);
        m.cue_einschalten();
        m.booth_einschalten();
        schicke(&mut m, AudioBefehl::KanaeleSetzen(6));
        for (k, d) in DeckId::alle().into_iter().take(6).enumerate() {
            let rate = [48_000u32, 44_100, 96_000][k % 3];
            let ton = ton_mit_rate(180.0 + 70.0 * k as f32, 0.08, 3 * rate as usize, rate);
            assert!(m.befehl(AudioBefehl::DeckLade(d, ton)).is_none());
            schicke(&mut m, AudioBefehl::DeckGainDb(d, 0.0));
            if k % 2 == 1 {
                schicke(&mut m, AudioBefehl::DeckLoop(d, 1_000, 30_000));
            }
            schicke(&mut m, AudioBefehl::DeckPlay(d));
        }
        schicke(&mut m, AudioBefehl::Pfl(DeckId::A, true));
        schicke(
            &mut m,
            AudioBefehl::Pfl(DeckId::neu(4).expect("Kanal"), true),
        );
        schicke(
            &mut m,
            AudioBefehl::EffektSetzen {
                typ: Effekttyp::Hall,
                send: 0.3,
                zeit_s: 0.25,
                laenge: 0.5,
                daempfung: 0.3,
            },
        );
        schicke(&mut m, AudioBefehl::CuePegel(1.0));
        schicke(&mut m, AudioBefehl::CueMix(0.3));
        m
    }

    /// Ein Zufallsbefehl an einen der sechs Kanäle: alles, was den Zug eines Kanals verändert (Transport, Suche, Pitch und
    /// Key-Lock, Fader, Trim, Bänder, Trennung, Filter, PFL, Send, Insert-Slot, Crossfader), dazu das Ziel des Sequenzers,
    /// das einen Kanal aus dem Blockweg nimmt.
    fn zufall_kanalzug(m: &mut Mixer, w: &mut Wuerfel) {
        let k = DeckId::neu(w.bis(6) as u8).expect("Kanal");
        match w.bis(16) {
            0 => schicke(m, AudioBefehl::DeckPlay(k)),
            1 => schicke(m, AudioBefehl::DeckPause(k)),
            2 => schicke(
                m,
                AudioBefehl::DeckGainDb(k, [-20.0f32, -6.0, 0.0][w.bis(3)]),
            ),
            3 => {
                let band = Band::alle()[w.bis(3)];
                schicke(
                    m,
                    AudioBefehl::DeckEqGain(k, band, [0.0f32, 0.5, 1.0, 1.5][w.bis(4)]),
                );
            }
            4 => {
                let (tief, hoch) =
                    [(120.0f32, 6000.0f32), (250.0, 2500.0), (400.0, 1800.0)][w.bis(3)];
                schicke(m, AudioBefehl::DeckEqTrennung(k, tief, hoch));
            }
            5 => schicke(
                m,
                AudioBefehl::DeckFilter(
                    k,
                    [-0.4f32, 0.0, 0.4, 0.0][w.bis(4)],
                    crate::audio::dsp::Q_NEUTRAL,
                ),
            ),
            6 => schicke(m, AudioBefehl::DeckTrimDb(k, [-6.0f32, 0.0, 3.0][w.bis(3)])),
            7 => schicke(m, AudioBefehl::Pfl(k, w.bis(2) == 1)),
            8 => schicke(
                m,
                AudioBefehl::DeckSendGain(k, [0.0f32, 0.3, 1.0][w.bis(3)]),
            ),
            9 => schicke(m, AudioBefehl::DeckSuche(k, 1_000 * w.bis(40) as u64)),
            10 => schicke(
                m,
                AudioBefehl::KanalEffektSetzen {
                    deck: k,
                    typ: if w.bis(2) == 0 {
                        Effekttyp::Echo
                    } else {
                        Effekttyp::Hall
                    },
                    anteil: 0.5,
                    zeit_s: 0.1,
                    laenge: 0.4,
                    daempfung: 0.2,
                    umgangen: w.bis(2) == 0,
                },
            ),
            11 => schicke(
                m,
                AudioBefehl::Crossfader {
                    a: [0.0f32, 0.7, 1.0][w.bis(3)],
                    b: [0.0f32, 0.7, 1.0][w.bis(3)],
                },
            ),
            12 => schicke(m, AudioBefehl::DeckPitch(k, [1.0f64, 1.04, 0.97][w.bis(3)])),
            13 => schicke(m, AudioBefehl::DeckKeylock(k, w.bis(2) == 1)),
            14 => {
                let ziel = if w.bis(3) == 0 { None } else { Some(k) };
                schicke_seq(m, SeqBefehl::Ziel(ziel));
            }
            _ => schicke_seq(
                m,
                if w.bis(2) == 0 {
                    SeqBefehl::Stop
                } else {
                    SeqBefehl::Start
                },
            ),
        }
    }

    /// Rendert alle drei Busse in Blöcken der Größe `block`.
    fn rendere_busse_je(m: &mut Mixer, frames: usize, block: usize, busse: &mut Busse) {
        let mut puffer = vec![0.0f32; block * KANAELE];
        let mut cue = vec![0.0f32; block * 2];
        let mut booth = vec![0.0f32; block * 2];
        let mut fertig = 0;
        while fertig < frames {
            let jetzt = block.min(frames - fertig);
            let (teil, cue_teil, booth_teil) = (
                &mut puffer[..jetzt * KANAELE],
                &mut cue[..jetzt * 2],
                &mut booth[..jetzt * 2],
            );
            m.rendere_mit_bussen_ereignissen(teil, KANAELE, Some(cue_teil), Some(booth_teil), None);
            busse.0.extend_from_slice(teil);
            busse.1.extend_from_slice(cue_teil);
            busse.2.extend_from_slice(booth_teil);
            fertig += jetzt;
        }
    }

    /// Der Zustand aller Kanalzüge (Isolatoren, Bänder, Blenden, Filter, Glätter, Pegelmesser) als Text: Debug schreibt
    /// jede Zahl so, dass sie Bit für Bit wiederkommt.
    fn kanalzug_stand(m: &Mixer) -> String {
        format!(
            "{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}|{:?}",
            m.eq,
            m.eq_gain,
            m.eq_blende,
            m.filter,
            m.trim,
            m.fader,
            m.xfade,
            m.deck_send,
            m.deck_pegel,
            m.deck_pegel_vor
        )
    }

    /// Ein Zufallslauf der Blockweg-Szene: einschwingen, dann dreißig Gruppen aus einem bis drei Befehlen mit je einem bis
    /// vier Blöcken — die Blockgröße je Seed aus 1, 7, 127, 128, 129, 480 und 1024 (unter, an und über einem Teilblock).
    /// `aus`: der Blockweg aus (der Bezug). Rückgabe: die Busse, der Zustand der Kanalzüge danach und die Zahl der
    /// Kanal-Teilblöcke des Blockwegs.
    fn kanalblock_lauf(seed: u64, aus: bool, mutant: u8) -> (Busse, String, u64) {
        let mut w = Wuerfel::neu(seed);
        let block = [1usize, 7, 127, 128, 129, 480, 1024][w.bis(7)];
        let mut m = kanalblock_szene();
        m.kanalblock_aus = aus;
        m.kanalblock_mutant = mutant;
        let mut busse: Busse = (Vec::new(), Vec::new(), Vec::new());
        rendere_busse_je(&mut m, 4_800, block, &mut busse);
        for _ in 0..30 {
            for _ in 0..=w.bis(3) {
                zufall_kanalzug(&mut m, &mut w);
            }
            rendere_busse_je(&mut m, (1 + w.bis(4)) * block.max(64), block, &mut busse);
        }
        let stand = kanalzug_stand(&m);
        (busse, stand, m.kanalbloecke_gerechnet)
    }

    /// Der Blockweg ist Bit für Bit die Mischschleife: 24 feste Seeds, je mit eigener Blockgröße und eigenem
    /// Befehlsstrom; verglichen werden Summe, Cue und Booth Bit für Bit und danach der ganze Zustand der Kanalzüge.
    #[test]
    fn der_blockweg_ist_bitgleich_zur_mischschleife() {
        const SEEDS: u64 = 24;
        let mut gerechnet = 0u64;
        let mut klingend = 0u64;
        let mut mutant_isolator = 0u64;
        let mut mutant_send = 0u64;
        for seed in 0..SEEDS {
            let (bezug, bezug_stand, bezug_bloecke) = kanalblock_lauf(seed, true, 0);
            assert_eq!(
                bezug_bloecke, 0,
                "Seed {seed}: der Bezug rechnet ohne Blockweg"
            );
            if bezug.0.iter().any(|x| x.abs() > 0.001) && bezug.1.iter().any(|x| x.abs() > 0.001) {
                klingend += 1;
            }
            let (lauf, stand, bloecke) = kanalblock_lauf(seed, false, 0);
            gerechnet += bloecke;
            assert!(
                busse_bitgleich(&lauf, &bezug),
                "Seed {seed}: die Busse weichen ab (größter Abstand {:.2e})",
                busse_abstand(&lauf, &bezug, 0)
            );
            assert!(
                stand == bezug_stand,
                "Seed {seed}: der Zustand der Kanalzüge weicht ab"
            );
            for (bit, zaehler) in [(1u8, &mut mutant_isolator), (2, &mut mutant_send)] {
                let (m_lauf, m_stand, _) = kanalblock_lauf(seed, false, bit);
                if !busse_bitgleich(&m_lauf, &bezug) || m_stand != bezug_stand {
                    *zaehler += 1;
                }
            }
        }
        eprintln!(
            "Blockweg: {SEEDS} Seeds bitgleich, {gerechnet} Kanal-Teilblöcke im Blockweg, {klingend} Bezüge klingen; Mutanten gefunden: Isolator in der Ruhe {mutant_isolator}, Send-Klammerung {mutant_send}"
        );
        assert!(
            klingend >= SEEDS * 3 / 4,
            "nur {klingend} Bezüge klingen auf Summe und Cue — der Vergleich misst nichts"
        );
        assert!(
            gerechnet >= SEEDS * 200,
            "der Blockweg rechnete kaum: {gerechnet} Kanal-Teilblöcke"
        );
        assert!(
            mutant_isolator > 0 && mutant_send > 0,
            "die Abnahme sieht einen Mutanten nicht (Isolator {mutant_isolator}, Send {mutant_send})"
        );
    }

    #[test]
    fn abfallsuche_nur_bei_offenem_umbau() {
        let mut m = Mixer::neu(48_000.0);
        let folge = |revision| {
            crate::audio::Effektfolge::vorbereiten(&[], 48_000, 120.0, revision, Arc::default())
                .expect("leere Folge")
        };
        let ziel = crate::audio::EffektZiel::Deck {
            deck: crate::deck::DeckId::A,
        };
        let mut block = [0.0f32; 960];
        for _ in 0..10 {
            m.rendere(&mut block, 2);
            assert!(m.effektfolgen_abfall().is_none());
        }
        assert_eq!(m.effektfolgen_suchen, 0, "ohne Umbau sucht niemand");
        assert!(
            m.befehl(crate::commands::AudioBefehl::EffektfolgeSetzen(
                ziel,
                folge(1)
            ))
            .is_none()
        );
        m.rendere(&mut block, 2);
        assert!(
            m.effektfolgen_abfall().is_none(),
            "die erste Folge verdrängt nichts"
        );
        assert!(
            !m.effektfolgen_offen,
            "ohne wartenden Kasten fällt der Merker"
        );
        let vorher = m.effektfolgen_suchen;
        assert!(
            m.befehl(crate::commands::AudioBefehl::EffektfolgeSetzen(
                ziel,
                folge(2)
            ))
            .is_none()
        );
        let mut abfall = 0;
        for _ in 0..20 {
            m.rendere(&mut block, 2);
            if m.effektfolgen_abfall().is_some() {
                abfall += 1;
            }
        }
        assert_eq!(abfall, 1, "genau der eine verdrängte Kasten");
        assert!(!m.effektfolgen_offen, "nach dem Umbau fällt der Merker");
        let nachher = m.effektfolgen_suchen;
        assert!(nachher > vorher, "Kontrolle: der Umbau hat gesucht");
        for _ in 0..50 {
            m.rendere(&mut block, 2);
            assert!(m.effektfolgen_abfall().is_none());
        }
        assert_eq!(
            m.effektfolgen_suchen, nachher,
            "nach dem Umbau sucht niemand mehr"
        );
    }
}
