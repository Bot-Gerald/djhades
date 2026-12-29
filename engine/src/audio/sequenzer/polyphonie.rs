//! Vorallokierte, instanzgenaue Stimmenverwaltung.
//!
//! Dieser Kern kennt das Projektmodell absichtlich nicht. Alle Felder sind `Copy`,
//! alle Stimmen und Pluck-Leitungen entstehen beim Bau des Sequenzers. Start, Ende,
//! Voice-Stealing und Rendern allozieren und sperren daher nicht.

use super::clip::ClipAbspieler;
use super::geraete::{GERAET_PARAM_MAX, GeraeteStimme, GeraeteZustand, Innen, Metallquelle};
use super::pluck::{Leitung, PLUCK_LEITUNG};
use super::{Clip, KlangParam, Klangzustand, MAX_STIMMEN};

/// Die Legacy-Bank des 16-Step-Sequenzers liegt daneben und bleibt dadurch
/// bitkompatibel. Bei Uebernahme einer dieser Stimmen kann der alte Klang in
/// eine ebenso grosse, feste Ausklangbank wechseln.
pub const MAX_POLY_STIMMEN: usize = 64;
const MAX_AUSKLANG_STIMMEN: usize = MAX_POLY_STIMMEN;
const _: () = assert!(
    MAX_POLY_STIMMEN <= u64::BITS as usize
        && MAX_POLY_STIMMEN + MAX_AUSKLANG_STIMMEN <= u8::MAX as usize + 1
);

/// Eindeutige Noteninstanz ohne Abhaengigkeit vom Projektmodul.
///
/// `generation` stammt aus dem Callback-Payload. Damit unterscheiden sich zwei
/// Instanzen desselben Patterns, Ratchets und Loopdurchlaeufe auch bei gleicher
/// Tonhoehe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C)]
pub struct NotenInstanzId {
    pub generation: u32,
    pub container: u32,
    pub event: u32,
    pub occurrence: u32,
    pub loop_iteration: u32,
    pub sub_index: u16,
    pub reserved: u16,
}

/// `container` der Klaviatur-Schluessel aus [`NotenInstanzId::taste`].
///
/// Ein eigener Wert neben dem Legacy-Container (`u32::MAX`): Beide Wege
/// zur Klaviatur bleiben dadurch unterscheidbar, und
/// [`Stimmenpool::beende_klaviatur`] erkennt an genau diesen zwei Zahlen,
/// welche Instanz von einer Taste stammt und welche von einem
/// Projektereignis.
const KLAVIATUR_CONTAINER: u32 = u32::MAX - 1;

impl NotenInstanzId {
    /// Fester Schluessel fuer die alte spurbezogene Klaviatur-API.
    #[inline]
    pub(crate) const fn legacy(spur: usize) -> Self {
        Self {
            generation: u32::MAX,
            container: u32::MAX,
            event: spur as u32,
            occurrence: 0,
            loop_iteration: 0,
            sub_index: 0,
            reserved: 0,
        }
    }

    /// Schluessel eines einzelnen Tastendrucks.
    ///
    /// Die Oberflaeche zaehlt je Tastendruck eine `instanz` hoch; sie steht
    /// in `occurrence`. Die Notennummer steht in `sub_index` und ist damit
    /// Teil des Schluessels: Ein Note-Off kann nie eine andere Tonhoehe
    /// treffen, auch dann nicht, wenn zwei gleichzeitig offene Oberflaechen
    /// unabhaengig voneinander bei derselben Zahl zaehlen.
    #[inline]
    pub(crate) const fn taste(spur: usize, note: u8, instanz: u16) -> Self {
        Self {
            generation: u32::MAX,
            container: KLAVIATUR_CONTAINER,
            event: spur as u32,
            occurrence: instanz as u32,
            loop_iteration: 0,
            sub_index: note as u16,
            reserved: 0,
        }
    }

    /// Ob dieser Schluessel von der Klaviatur stammt — alter oder neuer Draht.
    #[inline]
    const fn von_der_klaviatur(&self) -> bool {
        self.container == u32::MAX || self.container == KLAVIATUR_CONTAINER
    }
}

/// Stereoabgriff vor dem Kanalzug, mit vollständiger Identität der einzelnen Stimme.
pub type StereoStimmenAbgriff<'a> = dyn FnMut(NotenInstanzId, usize, (f32, f32)) -> f32 + 'a;

/// Wann eine gestartete Instanz loslaesst.
///
/// Wer eine Schritt-Gatelaenge anschliesst, schickt ein Note-Off und keine
/// Frameszahl.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum NotenDauer {
    /// Note-Off beendet genau diese Instanz.
    Gate,
    /// Der Klang beziehungsweise das Sample laeuft bis zu seinem eigenen
    /// Ende; ein musikalisches Note-Off wird ignoriert.
    OneShot,
}

/// Spielweise einer Spur. `Poly` ist die Vorgabe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StimmenModus {
    /// Jede Instanz erhaelt eine eigene Stimme.
    #[default]
    Poly,
    /// Ein neuer Anschlag blendet vorherige Instanzen derselben Spur aus.
    Mono,
    /// Monophone Legato-Uebergabe ohne Tonhoehenfahrt. Der alte Ton blendet
    /// waehrend `uebergang_frames` aus, der neue Zielton gleichzeitig ein.
    Legato { uebergang_frames: u32 },
    /// Monophone Portamento-Fahrt vom letzten Ton zum neuen Ziel. Der
    /// vorbereitete Phasenschritt wird je Frame mit einem konstanten Faktor
    /// skaliert und am Ende exakt auf die Zielnote gerastet.
    Glide { gleit_frames: u32 },
}

/// Adressierbarer Platz samt lokaler Uebernahmegeneration.
///
/// Die Generation steigt bei jeder Wiederbelegung. Ein veralteter Griff kann
/// dadurch eine spaeter in demselben Platz gestartete Stimme nicht treffen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(C)]
pub struct Stimmenkennung {
    pub platz: u8,
    pub generation: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Haltung {
    Frei,
    Gehalten,
    Sustain,
    Losgelassen,
    ErzwungenerAusklang,
}

#[allow(
    clippy::large_enum_variant,
    reason = "jede Stimme trägt ihre Quelle selbst; eingepackt müsste der Callback bei jedem Anschlag allozieren"
)]
#[derive(Debug, Clone, Copy)]
enum Stimmenquelle {
    Leer,
    Klang(Klangzustand),
    Sample(ClipAbspieler),
}

impl Stimmenquelle {
    #[inline]
    fn ruht(&self) -> bool {
        match self {
            Self::Leer => true,
            Self::Klang(klang) => klang.ruht(),
            Self::Sample(sample) => sample.ruht(),
        }
    }

    #[inline]
    fn loslassen(&mut self, ausklang_pro_frame: f32) {
        match self {
            Self::Klang(klang) => klang.loslassen(),
            Self::Sample(sample) => sample.loslassen(ausklang_pro_frame),
            Self::Leer => {}
        }
    }

    /// Beide Seiten dieses Frames, wenn die Quelle welche hat: eine Stereostimme oder ein Stereo-Sample.
    #[inline]
    fn seiten(&mut self, leitung: &mut Leitung, clip: &Clip) -> Option<(f32, f32)> {
        match self {
            Self::Klang(klang) if klang.ist_stereo() => {
                Some(klang.naechstes_stereo_aus(leitung, clip))
            }
            Self::Sample(sample) if clip.ist_stereo() => Some(clip.naechstes_seiten_fuer(sample)),
            _ => None,
        }
    }

    #[inline]
    fn saeubere(&mut self) {
        if let Self::Klang(klang) = self {
            klang.saeubere();
        }
    }

    #[inline]
    fn setze_param(&mut self, param: KlangParam, wert: f32) {
        if let Self::Klang(klang) = self {
            klang.setze_param(param, wert);
        }
    }

    #[inline]
    fn setze_filter_faktor(&mut self, faktor: f32) {
        if let Self::Klang(klang) = self {
            klang.setze_filter_faktor(faktor);
        }
    }

    #[inline]
    fn skaliere_tonhoehe(&mut self, faktor: f32) {
        match self {
            Self::Klang(klang) => klang.skaliere_tonhoehe(faktor),
            Self::Sample(sample) => sample.skaliere_tonhoehe(faktor),
            Self::Leer => {}
        }
    }

    #[inline]
    fn setze_note_exakt(&mut self, note: u8, grundnote: u8) {
        match self {
            Self::Klang(klang) => klang.setze_note_exakt(note),
            Self::Sample(sample) => {
                let faktor = (2.0_f64).powf((f64::from(note) - f64::from(grundnote)) / 12.0);
                sample.setze_tonfaktor(faktor);
            }
            Self::Leer => {}
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PolyStimme {
    id: Option<NotenInstanzId>,
    spur: u8,
    note: u8,
    kennung_generation: u32,
    quelle: Stimmenquelle,
    haltung: Haltung,
    one_shot: bool,
    start_reihenfolge: u64,
    letzter_betrag: f32,
    letzter_wert: f32,
    /// Der letzte Wert der rechten Seite. Bei einer Monostimme derselbe wie `letzter_wert`; gebraucht
    /// wird er nur als Haltewert einer abgegebenen Stimme (`store_live_tail`).
    letzter_wert_r: f32,
    gerendert: bool,
    ausblend_gain: f32,
    ausblend_schritt: f32,
    einblend_gain: f32,
    einblend_schritt: f32,
    gleit_rest: u32,
    gleit_faktor: f32,
    gleit_ziel: u8,
    /// Samplegrundnote des begonnenen Quellvertrags, auch im Tail unverändert.
    sample_grundnote: u8,
    leitung: u8,
    alter: u32,
    /// Stimmeneinheiten dieses Tons im Livebudget (`livebudget::gewicht`); ein Sample zählt 1, in Stereo 2.
    gewicht: u8,
    /// Ob [`Stimmenverwaltung::saeubere`] sie seit ihrem Anschlag schon einmal gewogen hat.
    gewogen: bool,
    /// Länge der Kosinusrampe eines erzwungenen Ausklangs in Frames; 0 heisst die lineare Rampe der alten Klänge.
    /// Nur Gerätestimmen klingen über `0,5 · (1 + cos(πk/N))` aus.
    kosinus_n: u32,
    kosinus_k: u32,
    anschlag: u8,
    /// Der Ton, den diese Stimme vor ihrer letzten Bindung sang ([`Stimmenverwaltung::gib_zurueck`]);
    /// [`KEIN_TON`]: keiner.
    vorher: u8,
}

/// Keine MIDI-Note.
const KEIN_TON: u8 = u8::MAX;

impl PolyStimme {
    /// Ob dieser Ton jedem fremden den Vortritt lässt ([`super::geraete::GeraeteStimme::weicht`]).
    #[inline]
    fn weicht(&self) -> bool {
        matches!(
            &self.quelle,
            Stimmenquelle::Klang(Klangzustand::Geraet(g)) if g.stimme().weicht()
        )
    }

    /// Ob dieser Ton einem mehrstimmigen Gerät gehört: Sein Ausklang nach dem Loslassen steht hinter einem gehaltenen
    /// Chorton zurück. Trommeln und die einstimmigen Bässe gehören nicht dazu.
    #[inline]
    fn ist_mehrstimmig(&self) -> bool {
        matches!(
            &self.quelle,
            Stimmenquelle::Klang(Klangzustand::Geraet(g)) if g.stimme().ist_poly()
        )
    }

    const fn leer(leitung: usize) -> Self {
        Self {
            id: None,
            spur: 0,
            note: 0,
            kennung_generation: 0,
            quelle: Stimmenquelle::Leer,
            haltung: Haltung::Frei,
            one_shot: false,
            start_reihenfolge: 0,
            letzter_betrag: 0.0,
            letzter_wert: 0.0,
            letzter_wert_r: 0.0,
            gerendert: false,
            ausblend_gain: 1.0,
            ausblend_schritt: 0.0,
            einblend_gain: 1.0,
            einblend_schritt: 0.0,
            gleit_rest: 0,
            gleit_faktor: 1.0,
            gleit_ziel: 0,
            sample_grundnote: super::BASIS_NOTE,
            leitung: leitung as u8,
            alter: 0,
            gewicht: 1,
            gewogen: false,
            kosinus_n: 0,
            kosinus_k: 0,
            anschlag: 0,
            vorher: KEIN_TON,
        }
    }

    #[inline]
    fn belegt(&self) -> bool {
        self.haltung != Haltung::Frei
    }

    #[inline]
    fn ist_sample(&self) -> bool {
        matches!(self.quelle, Stimmenquelle::Sample(_))
    }

    #[inline]
    fn beginne_release(&mut self, sustain: bool, ausklang_pro_frame: f32) -> bool {
        if !self.belegt() || matches!(self.haltung, Haltung::ErzwungenerAusklang) {
            return false;
        }
        if matches!(self.haltung, Haltung::Losgelassen | Haltung::Sustain) {
            return false;
        }
        if sustain {
            self.haltung = Haltung::Sustain;
        } else {
            self.haltung = Haltung::Losgelassen;
            self.quelle.loslassen(ausklang_pro_frame);
        }
        true
    }

    #[inline]
    fn sustain_freigeben(&mut self, ausklang_pro_frame: f32) -> bool {
        if self.haltung != Haltung::Sustain {
            return false;
        }
        self.haltung = Haltung::Losgelassen;
        self.quelle.loslassen(ausklang_pro_frame);
        true
    }

    /// Erzwingt den Ausklang: alte Klänge linear über `frames`, Gerätestimmen über die Kosinusrampe von `kosinus`
    /// Frames ab ihrem aktuellen Pegel. Ein weiterer Choke ändert nichts mehr, verlängert also nie.
    #[inline]
    fn erzwinge_ausklang(&mut self, frames: u32, kosinus: u32) -> bool {
        if !self.belegt() || self.haltung == Haltung::ErzwungenerAusklang {
            return false;
        }
        let frames = frames.max(1);
        self.haltung = Haltung::ErzwungenerAusklang;
        self.ausblend_gain = 1.0;
        self.ausblend_schritt = 1.0 / frames as f32;
        self.kosinus_k = 0;
        self.kosinus_n = if matches!(self.quelle, Stimmenquelle::Klang(Klangzustand::Geraet(_))) {
            kosinus.max(1)
        } else {
            0
        };
        true
    }

    #[inline]
    fn nach_sample(&mut self, wert: f32) -> f32 {
        self.alter = self.alter.saturating_add(1);
        let mut faktor = 1.0;
        if self.einblend_schritt > 0.0 {
            faktor *= self.einblend_gain;
            self.einblend_gain = (self.einblend_gain + self.einblend_schritt).min(1.0);
            if self.einblend_gain >= 1.0 {
                self.einblend_schritt = 0.0;
            }
        }
        if self.haltung == Haltung::ErzwungenerAusklang && self.kosinus_n > 0 {
            // Kosinusrampe der Gerätestimmen, k = 0 … N; bei k = N ist der Faktor 0 und der Platz frei.
            let k = self.kosinus_k;
            let rampe = 0.5
                * (1.0
                    + (core::f32::consts::PI * k.min(self.kosinus_n) as f32
                        / self.kosinus_n as f32)
                        .cos());
            faktor *= rampe;
            self.ausblend_gain = rampe;
            self.kosinus_k = k.saturating_add(1);
            if k >= self.kosinus_n {
                self.ausblend_gain = 0.0;
                self.haltung = Haltung::Frei;
                self.id = None;
                self.quelle = Stimmenquelle::Leer;
            }
        } else if self.haltung == Haltung::ErzwungenerAusklang {
            faktor *= self.ausblend_gain;
            self.ausblend_gain -= self.ausblend_schritt;
            if self.ausblend_gain <= 0.0 {
                self.ausblend_gain = 0.0;
                self.haltung = Haltung::Frei;
                self.id = None;
                self.quelle = Stimmenquelle::Leer;
            }
        }
        if self.gleit_rest > 0 && self.belegt() {
            self.gleit_rest -= 1;
            if self.gleit_rest == 0 {
                // Exaktes Ziel statt einer fortgesetzten Multiplikation mit
                // Rundungsrest; die teure Notenvorbereitung laeuft einmal.
                self.quelle
                    .setze_note_exakt(self.gleit_ziel, self.sample_grundnote);
            } else {
                self.quelle.skaliere_tonhoehe(self.gleit_faktor);
            }
        }
        let aus = wert * faktor;
        self.letzter_betrag = aus.abs();
        self.letzter_wert = aus;
        self.letzter_wert_r = aus;
        self.gerendert = true;
        aus
    }
}

/// Die weiche Blendkurve der Klaureste (Smoothstep): 1 bei `r = 1`, 0 bei `r = 0`, an beiden Enden ohne Knick —
/// eine lineare Blende hat dort einen, und den hört man als leises Klicken.
#[inline]
fn weich(r: f32) -> f32 {
    r * r * (3.0 - 2.0 * r)
}

/// So viele Werte am Anfang jeder Leitung beschreibt ein Gerät im Callback.
const LEITUNG_VORAB: usize = super::geraete::LEITUNG_VORAB;
const _: () = assert!(LEITUNG_VORAB > 0 && LEITUNG_VORAB <= PLUCK_LEITUNG);

/// Die Leitungen sind null-alloziert: Ihre Seiten entstehen erst beim ersten Beschreiben. Ohne diesen Schritt
/// geschähe das im Callback, beim ersten Einsatz von Charons Drive auf einem Platz (`fill(0.0)` beim Einschalten)
/// oder beim ersten Pluck; ein Seitenfehler ist ein Eintritt in den Kern, meist einige µs, unter Speicherdruck
/// unbegrenzt. Beschrieben wird der Wert, der dort schon steht (+0,0), also klingt nichts anders.
fn vorab_beruehren(leitungen: &mut [f32], vorab: usize) {
    for leitung in leitungen.as_chunks_mut::<PLUCK_LEITUNG>().0 {
        if let Some(anfang) = leitung.get_mut(..vorab) {
            std::hint::black_box(anfang).fill(0.0);
        }
    }
}

/// Die tiefste Pluck-Note, deren ganze Anregung vorab beschriebene Seiten trifft: MIDI 24 (C1, 32,70 Hz).
const PLUCK_VORAB_NOTE: u8 = 24;
/// Werte je Seite (4 KiB unter Windows x64).
const SEITE_WERTE: usize = 4096 / size_of::<f32>();

/// Ein Pluck-Anschlag füllt rund `Fs/f` Werte (`laenge` liegt immer darunter), Charons Drive die ersten
/// `LEITUNG_VORAB`, die Räume von Thanatos (Clap hinter dem Drive, Grollen) bis
/// [`super::geraete::thanatos_leitung_bedarf`]. Gerechnet wird das Grössere von `Fs/f(MIDI 24)` und dem Raumbedarf,
/// aufgerundet auf ganze Seiten, mindestens `LEITUNG_VORAB` und höchstens die Leitung. Es entscheidet der Raum des
/// Clap: 44,1 kHz 13 197 Werte → 13 312 (13 Seiten, 6,5 MiB je Pool), 48 und 96 kHz 14 342 → 15 360 (15 Seiten, 7,5
/// MiB).
fn vorab_laenge(abtastrate: f32) -> usize {
    let pluck =
        (abtastrate.max(1.0) / super::instrumente::frequenz(PLUCK_VORAB_NOTE)).ceil() as usize;
    let noetig = pluck.max(super::geraete::thanatos_leitung_bedarf(abtastrate));
    (noetig.div_ceil(SEITE_WERTE) * SEITE_WERTE).clamp(LEITUNG_VORAB, PLUCK_LEITUNG)
}

/// Die Leitung des Platzes `index` im flachen Leitungsfeld des Pools.
///
/// Echtzeit-Zone: `as_chunks_mut` rechnet nur `len / PLUCK_LEITUNG` (eine
/// Zweierpotenz) und alloziert nicht.
#[inline]
fn leitung_mut(leitungen: &mut [f32], index: usize) -> &mut Leitung {
    &mut leitungen.as_chunks_mut::<PLUCK_LEITUNG>().0[index]
}

/// So viele Kosinusrampen (zu 2 ms) dürfen die Töne eines Akkords auseinander beginnen, ohne aneinander zu binden:
/// 24 ms. Ein Lauf aus Vierundsechzigsteln bei 150 BPM bindet noch.
const AKKORD_RAMPEN: u32 = 12;

/// Die Struktur wird im Steuerpfad gebaut und danach nur noch in-place veraendert.
pub(super) struct Stimmenverwaltung {
    haupt: Box<[PolyStimme]>,
    ausklang: Box<[PolyStimme]>,
    /// Die Pluck-Leitungen aller Plaetze, flach hintereinander: Platz `i` liegt bei `i *
    /// PLUCK_LEITUNG ..`. Flach, damit der Bau ueber `vec![0.0f32; n]` geht und damit
    /// null-alloziert wird. Unberuehrte Seiten kosten so keinen Arbeitsspeicher; ein
    /// Pluck beruehrt nur `laenge` Werte seiner Leitung.
    leitungen: Box<[f32]>,
    platz_generation: [u32; MAX_POLY_STIMMEN],
    sustain: [bool; MAX_STIMMEN],
    modus: [StimmenModus; MAX_STIMMEN],
    grundnoten: [u8; MAX_STIMMEN],
    spur_limit: [u16; MAX_STIMMEN],
    reihenfolge: u64,
    belegte_bis: usize,
    ausklang_bis: usize,
    ausklang_frames: u32,
    /// Die Kosinusrampe der Gerätestimmen: `N = max(1, round(0,002 · Fs))`.
    kosinus_frames: u32,
    live_rest: [f32; MAX_STIMMEN],
    /// Derselbe Haltewert für die rechte Seite; eine Rampe für beide.
    live_rest_r: [f32; MAX_STIMMEN],
    live_rest_rampe: [f32; MAX_STIMMEN],
    live_rest_bits: u64,
    /// Belegte Haupt- und Ausklangplätze nach dem letzten Renderdurchlauf.
    zahl_haupt: u32,
    zahl_ausklang: u32,
    /// Die vorab gelesenen Sample-Paare des Renderdurchlaufs (Haupt, Ausklang) — fest im Pool statt je Frame ein
    /// genulltes Stapelfeld von 512 Byte (Grundlast je Sequenzer).
    paar_roh: [[f32; 2]; MAX_POLY_STIMMEN],
    // Nur Release-Testbeleg: wirkliche Samplepfade/hoerbare Samples, kein Produktzaehler.
    #[cfg(test)]
    owned_sample_rufe: [u64; 4],
    #[cfg(test)]
    owned_sample_paare: [u64; 2],
}

impl core::fmt::Debug for Stimmenverwaltung {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Stimmenverwaltung")
            .field("aktive_stimmen", &self.aktive_stimmen())
            .field("ausklangstimmen", &self.aktive_ausklaenge())
            .field("limit", &MAX_POLY_STIMMEN)
            .finish()
    }
}

impl Stimmenverwaltung {
    /// Allokiert den vollstaendigen Pool ausserhalb des Callbacks.
    pub(super) fn neu(abtastrate: f32) -> Self {
        let haupt: Box<[PolyStimme]> = (0..MAX_POLY_STIMMEN).map(PolyStimme::leer).collect();
        let ausklang: Box<[PolyStimme]> = (0..MAX_AUSKLANG_STIMMEN)
            .map(|i| PolyStimme::leer(MAX_POLY_STIMMEN + i))
            .collect();
        // Ein Steal tauscht nur zwei u8-Indizes. Ein flaches `f32`-Feld statt `vec![[0.0;
        // N]; M]`: Nur so erkennt `vec!` die Null und fordert genullten Speicher an, statt
        // 128 Vorlagen zu kopieren.
        let mut leitungen = vec![0.0f32; PLUCK_LEITUNG * (MAX_POLY_STIMMEN + MAX_AUSKLANG_STIMMEN)]
            .into_boxed_slice();
        vorab_beruehren(&mut leitungen, vorab_laenge(abtastrate));
        let ausklang_frames = (abtastrate.max(1.0) * super::CHOKE_MS * 0.001).round() as u32;
        Self {
            haupt,
            ausklang,
            leitungen,
            platz_generation: [0; MAX_POLY_STIMMEN],
            sustain: [false; MAX_STIMMEN],
            modus: [StimmenModus::Poly; MAX_STIMMEN],
            grundnoten: [super::BASIS_NOTE; MAX_STIMMEN],
            spur_limit: [MAX_POLY_STIMMEN as u16; MAX_STIMMEN],
            reihenfolge: 0,
            belegte_bis: 0,
            ausklang_bis: 0,
            ausklang_frames: ausklang_frames.max(1),
            kosinus_frames: ((abtastrate.max(1.0) * 0.002).round() as u32).max(1),
            live_rest: [0.0; MAX_STIMMEN],
            live_rest_r: [0.0; MAX_STIMMEN],
            live_rest_rampe: [0.0; MAX_STIMMEN],
            live_rest_bits: 0,
            zahl_haupt: 0,
            zahl_ausklang: 0,
            paar_roh: [[0.0; 2]; MAX_POLY_STIMMEN],
            #[cfg(test)]
            owned_sample_rufe: [0; 4],
            #[cfg(test)]
            owned_sample_paare: [0; 2],
        }
    }

    pub(super) fn setze_quellvertrag(&mut self, spur: usize, grundnote: u8, limit: u16) {
        if spur < MAX_STIMMEN {
            self.grundnoten[spur] = grundnote;
            self.spur_limit[spur] = limit.clamp(1, MAX_POLY_STIMMEN as u16);
        }
    }

    #[inline]
    pub(super) fn setze_modus(&mut self, spur: usize, modus: StimmenModus) {
        if spur < MAX_STIMMEN {
            self.modus[spur] = modus;
        }
    }

    #[inline]
    pub(super) fn setze_sustain(&mut self, spur: usize, gehalten: bool) {
        if spur >= MAX_STIMMEN || self.sustain[spur] == gehalten {
            return;
        }
        self.sustain[spur] = gehalten;
        if gehalten {
            return;
        }
        let rampe = 1.0 / self.ausklang_frames as f32;
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if usize::from(stimme.spur) == spur {
                let _ = stimme.sustain_freigeben(rampe);
            }
        }
    }

    /// Startet eine eigenstaendige Synth- oder Sample-Stimme.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn starte(
        &mut self,
        spur: usize,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
        vorlage: Klangzustand,
        clip: &Clip,
    ) -> Option<Stimmenkennung> {
        if spur >= MAX_STIMMEN
            || velocity == 0
            || (!clip.belegt() && matches!(vorlage, Klangzustand::Stumm))
        {
            return None;
        }
        // Freie Projektnoten und Vorhören benutzen den ganzen MIDI-Umfang.
        // Die begrenzten Legacy-Schritte klemmen bereits in ihren Settern.
        let note = note.min(127);
        let vorgabe_ausklang = self.ausklang_frames;

        // Ein doppeltes Note-On derselben Ereignisinstanz wird kontrolliert
        // neu angeschlagen. Es entstehen nie zwei Stimmen mit demselben ID.
        if let Some(i) = self.finde_id(id) {
            self.in_ausklang(i, vorgabe_ausklang);
        }

        let vorgaenger_note = self.letzte_note(spur);
        let (einblend_frames, start_note, gleit_frames) = match self.modus[spur] {
            StimmenModus::Poly => (0, note, 0),
            StimmenModus::Mono => {
                self.spur_in_ausklang(spur, vorgabe_ausklang);
                (vorgabe_ausklang, note, 0)
            }
            StimmenModus::Legato { uebergang_frames } => {
                let frames = uebergang_frames.max(1);
                self.spur_in_ausklang(spur, frames);
                (frames, note, 0)
            }
            StimmenModus::Glide { gleit_frames } => {
                let frames = gleit_frames.max(1);
                // Die alte Stimme braucht nur die kurze, klickfreie
                // Uebergabe. Die neue faehrt danach allein weiter.
                let uebergang = frames.min(vorgabe_ausklang);
                self.spur_in_ausklang(spur, uebergang);
                let start = vorgaenger_note.unwrap_or(note);
                (uebergang, start, if start != note { frames } else { 0 })
            }
        };

        let (platz, gestohlen) = self.platz_fuer(spur, u16::MAX);
        let einblend_frames = if gestohlen {
            einblend_frames.max(vorgabe_ausklang)
        } else {
            einblend_frames
        };

        self.platz_generation[platz] = self.platz_generation[platz].wrapping_add(1).max(1);
        self.reihenfolge = self.reihenfolge.wrapping_add(1);
        let kennung_generation = self.platz_generation[platz];
        let leitung_index = usize::from(self.haupt[platz].leitung);
        let staerke = f32::from(velocity) / 127.0;
        let tonfaktor =
            (2.0_f64).powf((f64::from(start_note) - f64::from(self.grundnoten[spur])) / 12.0);
        let quelle = if let Some(sample) = clip.neuer_abspieler(staerke, tonfaktor) {
            Stimmenquelle::Sample(sample)
        } else {
            let mut klang = vorlage;
            let klang_laenge = match dauer {
                NotenDauer::Gate => super::klang::HALTEN,
                // Sustainfaehige Synths muessen auch ohne TriggerOff zu
                // ihrer instrumenteigenen Haltedauer und Release gelangen.
                NotenDauer::OneShot => 0,
            };
            klang.anschlag(
                start_note,
                klang_laenge,
                staerke,
                leitung_mut(&mut self.leitungen, leitung_index),
            );
            if klang.ruht() {
                return None;
            }
            Stimmenquelle::Klang(klang)
        };
        let gleit_faktor = if gleit_frames > 0 {
            (2.0_f32).powf((f32::from(note) - f32::from(start_note)) / (12.0 * gleit_frames as f32))
        } else {
            1.0
        };
        let gewicht = match &quelle {
            Stimmenquelle::Klang(k) => super::livebudget::gewicht(k.art()),
            // Zwei Seiten sind zwei Faltungen.
            Stimmenquelle::Sample(_) if clip.ist_stereo() => 2,
            _ => 1,
        };
        self.haupt[platz] = PolyStimme {
            id: Some(id),
            spur: spur as u8,
            note,
            kennung_generation,
            quelle,
            haltung: Haltung::Gehalten,
            one_shot: matches!(dauer, NotenDauer::OneShot),
            start_reihenfolge: self.reihenfolge,
            letzter_betrag: 0.0,
            letzter_wert: 0.0,
            letzter_wert_r: 0.0,
            gerendert: false,
            ausblend_gain: 1.0,
            ausblend_schritt: 0.0,
            einblend_gain: if einblend_frames > 0 { 0.0 } else { 1.0 },
            einblend_schritt: if einblend_frames > 0 {
                1.0 / einblend_frames as f32
            } else {
                0.0
            },
            gleit_rest: gleit_frames,
            gleit_faktor,
            gleit_ziel: note,
            sample_grundnote: self.grundnoten[spur],
            leitung: leitung_index as u8,
            alter: 0,
            gewicht,
            gewogen: false,
            kosinus_n: 0,
            kosinus_k: 0,
            anschlag: velocity,
            vorher: KEIN_TON,
        };
        self.belegte_bis = self.belegte_bis.max(platz + 1);
        Some(Stimmenkennung {
            platz: platz as u8,
            generation: kennung_generation,
        })
    }

    /// Der Tonfaktor, mit dem eine Aufnahme auf `spur` diese Note liest.
    #[inline]
    pub(super) fn sample_tonfaktor(&self, spur: usize, note: u8) -> f64 {
        let grund = self
            .grundnoten
            .get(spur)
            .copied()
            .unwrap_or(super::BASIS_NOTE);
        (2.0_f64).powf((f64::from(note.min(127)) - f64::from(grund)) / 12.0)
    }

    /// Blendet jede klingende Aufnahme dieser Note auf `spur` aus, bevor dieselbe Stelle neu einsteigt: Ein Einzelschlag
    /// läuft über einen Musterwechsel hinaus, und zurück im alten Muster läge er sonst doppelt. Echtzeit-fest.
    pub(super) fn loese_aufnahme(&mut self, spur: usize, note: u8) {
        for i in 0..self.belegte_bis {
            let gleich = self.haupt.get(i).is_some_and(|s| {
                s.belegt()
                    && usize::from(s.spur) == spur
                    && s.note == note.min(127)
                    && matches!(s.quelle, Stimmenquelle::Sample(_))
            });
            if gleich {
                self.in_ausklang(i, self.ausklang_frames);
            }
        }
    }

    /// Echtzeit-fest: ein Gang durch die Bank, je Aufnahme eine Potenz.
    pub(super) fn loese_lange_aufnahmen(&mut self, clips: &[Clip], ab: f64) {
        for i in 0..self.belegte_bis {
            let lang = self.haupt.get(i).is_some_and(|s| {
                let spur = usize::from(s.spur);
                s.belegt()
                    && s.ist_sample()
                    && clips
                        .get(spur)
                        .is_some_and(|c| c.klangdauer(self.sample_tonfaktor(spur, s.note)) >= ab)
            });
            if lang {
                self.in_ausklang(i, self.ausklang_frames);
            }
        }
    }

    /// Einstieg mitten in der Aufnahme: Die eben gestartete Stimme liest dort weiter, wo sie `vor` Geraeteframes
    /// nach ihrem Anschlag staende, und blendet ueber die Laenge des erzwungenen Ausklangs ein, damit der Schnitt nicht
    /// klickt. Echtzeit-fest: ein Platz, keine Allokation.
    pub(super) fn steige_ein(&mut self, kennung: Stimmenkennung, clip: &Clip, vor: u32) {
        let platz = usize::from(kennung.platz);
        if self.platz_generation.get(platz) != Some(&kennung.generation) {
            return;
        }
        let blende = 1.0 / self.ausklang_frames.max(1) as f32;
        let Some((spur, note)) = self.haupt.get(platz).map(|s| (usize::from(s.spur), s.note))
        else {
            return;
        };
        let faktor = self.sample_tonfaktor(spur, note);
        let stimme = &mut self.haupt[platz];
        if let Stimmenquelle::Sample(cursor) = &mut stimme.quelle {
            clip.stelle_ein(cursor, vor, faktor);
            stimme.einblend_gain = 0.0;
            if stimme.einblend_schritt <= 0.0 {
                stimme.einblend_schritt = blende;
            }
        }
    }

    /// Ein Platz im Hauptbestand fuer einen neuen Start auf `spur`: das Opfer des Spurlimits, ein freier Platz oder
    /// das Opfer des ganzen Pools. Ein Opfer klingt ueber die Ausklangbank aus; `true` heisst gestohlen.
    fn platz_fuer(&mut self, spur: usize, deckel: u16) -> (usize, bool) {
        self.raeume_ruhende_haupt();
        let vorgabe_ausklang = self.ausklang_frames;
        if let Some(opfer) = self.spur_limit_opfer(spur, deckel) {
            self.in_ausklang(opfer, vorgabe_ausklang);
            (opfer, true)
        } else if let Some(frei) = self.haupt.iter().position(|stimme| !stimme.belegt()) {
            (frei, false)
        } else {
            let opfer = self.waehle_opfer();
            self.in_ausklang(opfer, vorgabe_ausklang);
            (opfer, true)
        }
    }

    /// Die juengste lebende Instanz einer Spur: belegt, nicht im erzwungenen Ausklang, klingend.
    fn lebende_instanz(&self, spur: usize) -> Option<usize> {
        self.haupt[..self.belegte_bis]
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                s.belegt()
                    && usize::from(s.spur) == spur
                    && s.haltung != Haltung::ErzwungenerAusklang
                    && !s.quelle.ruht()
            })
            .max_by_key(|(_, s)| s.start_reihenfolge)
            .map(|(i, _)| i)
    }

    /// Der Ton des gehaltenen Akkords, an den `note` bindet: unter den gleitenden Tönen der Spur der
    /// nächstgelegene, bei gleichem Abstand der älteste. Echtzeit-fest: ein Durchgang über die belegten Plätze.
    fn naechster_gleitender(&self, spur: usize, note: u8) -> Option<usize> {
        let eben = self.kosinus_frames * AKKORD_RAMPEN;
        self.haupt[..self.belegte_bis]
            .iter()
            .enumerate()
            .filter(|(_, s)| {
                usize::from(s.spur) == spur
                    && s.haltung == Haltung::Gehalten
                    && s.alter >= eben
                    && matches!(&s.quelle, Stimmenquelle::Klang(Klangzustand::Geraet(g)) if g.bindet(true))
            })
            .min_by_key(|(_, s)| (s.note.abs_diff(note), s.start_reihenfolge))
            .map(|(i, _)| i)
    }

    /// Ein gemeinsamer Ton zweier Akkorde, der nach seinem Nachbarn kommt. `note` bekommt sie zurück und bleibt liegen.
    /// Echtzeit-fest: ein Durchgang über die belegten Plätze.
    #[allow(clippy::too_many_arguments)]
    fn gib_zurueck(
        &mut self,
        spur: usize,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
        werte: &[f32; GERAET_PARAM_MAX],
        saat: u32,
        metall: Metallquelle,
    ) -> Option<(Stimmenkennung, (NotenInstanzId, u8, u8, NotenDauer))> {
        let eben = self.kosinus_frames * AKKORD_RAMPEN;
        let i = self.haupt[..self.belegte_bis].iter().position(|s| {
            usize::from(s.spur) == spur
                && s.haltung == Haltung::Gehalten
                && s.alter < eben
                && s.vorher == note
                && s.note != note
        })?;
        let stimme = &mut self.haupt[i];
        let weicht = (
            stimme.id?,
            stimme.note,
            stimme.anschlag,
            if stimme.one_shot {
                NotenDauer::OneShot
            } else {
                NotenDauer::Gate
            },
        );
        let Stimmenquelle::Klang(Klangzustand::Geraet(g)) = &mut stimme.quelle else {
            return None;
        };
        g.binde(note, velocity, werte, saat, metall);
        Some((self.uebernimm(i, id, note, velocity, dauer), weicht))
    }

    /// Die klingende Stimme des Platzes `i` gehört ab jetzt der Note `id`; ein spätes Note-Off der alten findet nichts mehr.
    fn uebernimm(
        &mut self,
        i: usize,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
    ) -> Stimmenkennung {
        self.platz_generation[i] = self.platz_generation[i].wrapping_add(1).max(1);
        self.reihenfolge = self.reihenfolge.wrapping_add(1);
        let stimme = &mut self.haupt[i];
        stimme.id = Some(id);
        stimme.note = note;
        stimme.anschlag = velocity;
        stimme.vorher = KEIN_TON;
        stimme.kennung_generation = self.platz_generation[i];
        stimme.haltung = Haltung::Gehalten;
        stimme.one_shot = matches!(dauer, NotenDauer::OneShot);
        stimme.start_reihenfolge = self.reihenfolge;
        stimme.alter = 0;
        Stimmenkennung {
            platz: i as u8,
            generation: self.platz_generation[i],
        }
    }

    /// Die Innenwerte der zuletzt angeschlagenen klingenden Stimme einer Spur und die Frames seit ihrem Anschlag.
    /// Ein Sample nennt keine.
    pub(super) fn innen(&self, spur: usize, clip: &Clip) -> Option<(Innen, u32)> {
        let stimme = self.haupt.get(self.lebende_instanz(spur)?)?;
        let ab = usize::from(stimme.leitung) * PLUCK_LEITUNG;
        let leitung = self.leitungen.get(ab..ab + PLUCK_LEITUNG).unwrap_or(&[]);
        let innen = match &stimme.quelle {
            Stimmenquelle::Klang(klang) => klang.innen(leitung, clip),
            _ => Innen::NICHTS,
        };
        Some((innen, stimme.alter))
    }

    /// Startet einen Schlag einer Geraetestimme.
    ///
    /// Anders als [`Self::starte`]: der rohe Anschlag geht an den Klang (die Akzentschwelle gilt am Rohwert),
    /// die Werte des Spurblocks und die Saat dieses Schlags gehen mit. Bindet die laufende Instanz der Spur
    /// ([`GeraeteZustand::bindet`], die Kick solange sie klingt), schlaegt der neue Schlag an ihr an und uebernimmt
    /// sie mit seiner Kennung; ein spaeteres Note-Off der alten Kennung findet nichts mehr.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn starte_geraet(
        &mut self,
        spur: usize,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
        vorlage: GeraeteZustand,
        werte: &[f32; GERAET_PARAM_MAX],
        saat: u32,
        metall: Metallquelle,
    ) -> Option<Stimmenkennung> {
        if spur >= MAX_STIMMEN || velocity == 0 {
            return None;
        }
        let note = note.min(127);
        if let Some(i) = self.finde_id(id) {
            self.in_ausklang(i, self.ausklang_frames);
        }
        if vorlage.bindet_je_ton()
            && let Some((liegt, (id, note, velocity, dauer))) =
                self.gib_zurueck(spur, id, note, velocity, dauer, werte, saat, metall)
        {
            // Der Nachbar sucht weiter, als käme er erst jetzt. Jede Rückgabe löscht das `vorher` ihrer Stimme, also endet das.
            let _ = self.starte_geraet(
                spur, id, note, velocity, dauer, vorlage, werte, saat, metall,
            );
            return Some(liegt);
        }
        let laufende = if vorlage.bindet_je_ton() {
            self.naechster_gleitender(spur, note)
        } else {
            self.lebende_instanz(spur)
        };
        if let Some(i) = laufende {
            let gehalten = self.haupt[i].haltung == Haltung::Gehalten;
            let stimme = &mut self.haupt[i];
            // Charon übernimmt seine klingende Instanz auch ohne Bindung: ein Neuanschlag mit erhaltener Phase
            // und erhaltenem Filter.
            if let Stimmenquelle::Klang(Klangzustand::Geraet(g)) = &mut stimme.quelle
                && g.stimme() == vorlage.stimme()
                && (g.bindet(gehalten) || g.uebernimmt())
            {
                if g.bindet(gehalten) {
                    g.binde(note, velocity, werte, saat, metall);
                } else {
                    g.anschlag(note, velocity, werte, saat, metall);
                }
                let vorher = self.haupt[i].note;
                let kennung = self.uebernimm(i, id, note, velocity, dauer);
                self.haupt[i].vorher = vorher;
                return Some(kennung);
            }
        }
        // Eine mehrstimmige Klangart lässt die klingenden Noten der Spur stehen; über ihrem Deckel nimmt die neue
        // die älteste über das Spurlimit. Alle anderen Gerätestimmen sind je Spur einstimmig, Kokytos auf Wunsch.
        let merkmale = vorlage.stimme().merkmale();
        let poly = merkmale.poly_deckel > 1 && !vorlage.stimme().einstimmig(werte);
        if !poly {
            self.spur_in_ausklang(spur, self.ausklang_frames);
        }
        let mut klang = vorlage;
        klang.anschlag(note, velocity, werte, saat, metall);
        if klang.ruht() {
            return None;
        }
        if klang.daempft() {
            for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
                if usize::from(stimme.spur) == spur
                    && let Stimmenquelle::Klang(Klangzustand::Geraet(g)) = &mut stimme.quelle
                {
                    g.daempfe();
                }
            }
        }
        let deckel = if poly { merkmale.poly_deckel } else { u16::MAX };
        let (platz, _gestohlen) = self.platz_fuer(spur, deckel);
        self.platz_generation[platz] = self.platz_generation[platz].wrapping_add(1).max(1);
        self.reihenfolge = self.reihenfolge.wrapping_add(1);
        let kennung_generation = self.platz_generation[platz];
        let leitung = self.haupt[platz].leitung;
        let mut neu = PolyStimme::leer(usize::from(leitung));
        neu.id = Some(id);
        neu.spur = spur as u8;
        neu.note = note;
        neu.anschlag = velocity;
        neu.kennung_generation = kennung_generation;
        neu.quelle = Stimmenquelle::Klang(Klangzustand::Geraet(klang));
        neu.haltung = Haltung::Gehalten;
        neu.one_shot = matches!(dauer, NotenDauer::OneShot);
        neu.start_reihenfolge = self.reihenfolge;
        neu.sample_grundnote = self.grundnoten[spur];
        neu.gewicht = merkmale.gewicht;
        self.haupt[platz] = neu;
        self.belegte_bis = self.belegte_bis.max(platz + 1);
        Some(Stimmenkennung {
            platz: platz as u8,
            generation: kennung_generation,
        })
    }

    /// Beendet genau die Instanz; One-shots bleiben ihrer Semantik gemaess
    /// unberuehrt.
    pub(super) fn beende(&mut self, id: NotenInstanzId) -> bool {
        let Some(i) = self.finde_id(id) else {
            return false;
        };
        if self.haupt[i].one_shot {
            return false;
        }
        let spur = usize::from(self.haupt[i].spur);
        let sustain = self.sustain[spur];
        let rampe = 1.0 / self.ausklang_frames as f32;
        self.haupt[i].beginne_release(sustain, rampe)
    }

    /// `#[cfg(test)]`, wie ihr einziger Aufrufer
    /// [`super::Sequenzer::beende_alle_generation`]: Im Betrieb kommt der
    /// Transportreset als eigenes Ereignis und geht durch `reset`.
    #[cfg(test)]
    pub(super) fn beende_generation(&mut self, generation: u32) -> usize {
        let mut n = 0;
        let frames = self.ausklang_frames;
        let kosinus = self.kosinus_frames;
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if stimme.id.is_some_and(|id| id.generation == generation)
                && stimme.erzwinge_ausklang(frames, kosinus)
            {
                n += 1;
            }
        }
        n
    }

    pub(super) fn reset(&mut self) -> usize {
        let mut n = 0;
        let frames = self.ausklang_frames;
        let kosinus = self.kosinus_frames;
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if stimme.erzwinge_ausklang(frames, kosinus) {
                n += 1;
            }
        }
        // `sustain` bleibt: Es ist eine Einstellung der Spur aus dem Projekt
        // (Klangladen, Render), kein Pedal. Ein Reset, der sie loeschte, liess
        // die Spur nach dem ersten Stopp anders spielen als ihre WAV.
        n
    }

    /// Laesst alle von der Klaviatur gehaltenen Instanzen los.
    ///
    /// Der Weg einer gedrueckten Taste beim Verbindungsende.
    ///
    /// Nur die Klaviatur, erkannt am `container` des Schluessels: Ein
    /// Projektereignis darf nicht mitsterben, wenn jemand seinen Browser schliesst.
    pub(super) fn beende_klaviatur(&mut self) -> usize {
        let rampe = 1.0 / self.ausklang_frames as f32;
        let sustain = self.sustain;
        let mut n = 0;
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if stimme.one_shot || !stimme.id.is_some_and(|id| id.von_der_klaviatur()) {
                continue;
            }
            let gehalten = sustain[usize::from(stimme.spur)];
            if stimme.beginne_release(gehalten, rampe) {
                n += 1;
            }
        }
        n
    }

    pub(super) fn beende_spuren_ab(&mut self, ab: usize) {
        let frames = self.ausklang_frames;
        let kosinus = self.kosinus_frames;
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if usize::from(stimme.spur) >= ab {
                let _ = stimme.erzwinge_ausklang(frames, kosinus);
            }
        }
    }

    pub(super) fn choke_spur(&mut self, spur: usize) {
        let frames = self.ausklang_frames;
        let kosinus = self.kosinus_frames;
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if usize::from(stimme.spur) == spur {
                let _ = stimme.erzwinge_ausklang(frames, kosinus);
            }
        }
    }

    /// Vor einem Sample-Eigentuemerwechsel muessen alle besitzfreien Cursor
    /// dieser Spur verschwinden. Nur kleine Copy-Zustaende werden geleert;
    /// kein `Arc` und keine Leitung faellt im Callback.
    pub(super) fn verwerfe_samples(&mut self, spur: usize) {
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if usize::from(stimme.spur) == spur && stimme.ist_sample() {
                Self::leere_stimme(stimme);
            }
        }
        for stimme in self.ausklang.iter_mut().take(self.ausklang_bis) {
            if usize::from(stimme.spur) == spur && stimme.ist_sample() {
                Self::leere_stimme(stimme);
            }
        }
        self.kuerze_grenzen();
    }

    /// Echtzeit-fest: nur kleine Copy-Zustände, keine Leitung und kein `Arc` fällt.
    pub(super) fn verwerfe_spur(&mut self, spur: usize) {
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if stimme.belegt() && usize::from(stimme.spur) == spur {
                Self::leere_stimme(stimme);
            }
        }
        for stimme in self.ausklang.iter_mut().take(self.ausklang_bis) {
            if stimme.belegt() && usize::from(stimme.spur) == spur {
                Self::leere_stimme(stimme);
            }
        }
        self.kuerze_grenzen();
    }

    pub(super) fn setze_param(&mut self, spur: usize, param: KlangParam, wert: f32) {
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if usize::from(stimme.spur) == spur {
                stimme.quelle.setze_param(param, wert);
            }
        }
    }

    /// `hand`: die Regler, die gerade die Hand führt. Echtzeit-Zone: eine Schleife über die belegten Plätze, keine
    /// Allokation.
    pub(super) fn setze_geraet_werte(
        &mut self,
        spur: usize,
        art: GeraeteStimme,
        werte: &[f32; GERAET_PARAM_MAX],
        hand: u64,
    ) {
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if usize::from(stimme.spur) == spur
                && let Stimmenquelle::Klang(Klangzustand::Geraet(g)) = &mut stimme.quelle
                && g.stimme() == art
            {
                #[cfg(test)]
                super::super::blockprobe::reglerblock(usize::from(stimme.leitung));
                g.setze_werte_mit_hand(werte, hand);
            }
        }
    }

    /// Ein anderes Tempo an alle klingenden Gerätestimmen (auch im Ausklang). Echtzeit-fest: eine Schleife über die
    /// belegten Plätze.
    pub(super) fn setze_geraet_tempo(&mut self, takt: super::geraete::Takt) {
        for stimme in self
            .haupt
            .iter_mut()
            .take(self.belegte_bis)
            .chain(self.ausklang.iter_mut().take(self.ausklang_bis))
        {
            if let Stimmenquelle::Klang(Klangzustand::Geraet(g)) = &mut stimme.quelle {
                g.setze_tempo(takt);
            }
        }
    }

    /// Der Gerätezustand der jüngsten lebenden Instanz einer Spur (für die Prüfvektoren).
    #[cfg(test)]
    pub(super) fn geraet_zustand(&self, spur: usize) -> Option<GeraeteZustand> {
        let i = self.lebende_instanz(spur)?;
        match self.haupt[i].quelle {
            Stimmenquelle::Klang(Klangzustand::Geraet(g)) => Some(g),
            _ => None,
        }
    }

    pub(super) fn setze_filter_faktor(&mut self, faktor: f32) {
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            stimme.quelle.setze_filter_faktor(faktor);
        }
    }

    /// Räumt Denormals und wiegt die Stimmen, deren Kosten vom Klang abhängen. Wahr, wenn ein frischer Ton dabei
    /// schwerer geworden ist als beim Anschlag gezählt. Ein laufender Ton, dessen Fahrt teurer wird, meldet nichts,
    /// sonst risse eine Klangfahrt andere Stimmen heraus.
    pub(super) fn saeubere(&mut self) -> bool {
        let mut gewachsen = false;
        for stimme in self
            .haupt
            .iter_mut()
            .take(self.belegte_bis)
            .chain(self.ausklang.iter_mut().take(self.ausklang_bis))
        {
            stimme.quelle.saeubere();
            // Eine Klangart, deren Kosten im Ton wandern, meldet je Block ihr Gewicht.
            if let Stimmenquelle::Klang(Klangzustand::Geraet(g)) = &stimme.quelle
                && let Some(gewicht) = g.gewicht_jetzt()
            {
                gewachsen |= !stimme.gewogen && gewicht > stimme.gewicht;
                stimme.gewicht = gewicht;
                stimme.gewogen = true;
            }
        }
        self.raeume_ruhende_haupt();
        self.kuerze_grenzen();
        gewachsen
    }

    #[inline]
    pub(super) fn ruht(&self) -> bool {
        self.belegte_bis == 0 && self.ausklang_bis == 0 && self.live_rest_bits == 0
    }

    /// Nur belegte Haupt-/Ausklanginstanzen; keine Schleife über 64 leere Spuren.
    ///
    /// Gesetzt wird die Spur nur aus `starte` (dort `spur < MAX_STIMMEN`); `checked_shl` macht die Maske davon
    /// unabhängig, und eine Spur jenseits der Wortbreite fällt aus der Maske, statt ein fremdes Bit zu setzen.
    ///
    /// Nur Tests: Im Betrieb gibt [`Self::naechste_summen`] dieselbe Maske aus seinem Renderdurchlauf zurück; die
    /// Tests halten beide gegeneinander.
    #[cfg(test)]
    pub(super) fn aktive_spurmaske(&self) -> u64 {
        self.haupt[..self.belegte_bis]
            .iter()
            .chain(self.ausklang[..self.ausklang_bis].iter())
            .filter(|s| s.belegt())
            .fold(self.live_rest_bits, |mask, s| {
                mask | 1u64.checked_shl(u32::from(s.spur)).unwrap_or(0)
            })
    }

    pub(super) fn aktive_stimmen(&self) -> usize {
        self.haupt[..self.belegte_bis]
            .iter()
            .filter(|stimme| stimme.belegt())
            .count()
    }

    /// Wie viele Instanzen dieser Pool rechnet (Haupt- und Ausklangbank) — der Stand des letzten Renderdurchlaufs.
    /// Ruht der Pool, null: Ein Weg, der ihn zwischen zwei Frames leert, hinterlässt keine Geisterzahl.
    #[inline]
    pub(super) fn live_zahl(&self) -> usize {
        if self.ruht() {
            return 0;
        }
        (self.zahl_haupt + self.zahl_ausklang) as usize
    }

    /// Trägt die belegten Plätze als Opferkandidaten ab Stelle `n` ein und gibt die neue Länge zurück.
    ///
    /// Rang: siehe [`super::livebudget::Kandidat::rang`]. Pegel ist der letzte Betrag, Alter die gerechneten Frames; jünger
    /// als `schutz` heißt geschützt.
    pub(super) fn live_kandidaten(
        &self,
        liste: &mut [super::livebudget::Kandidat],
        mut n: usize,
        schutz: u64,
        stumm: u64,
    ) -> usize {
        fn rang(ausklang: bool, haltung: Haltung, weicht: bool, mehrstimmig: bool) -> u8 {
            match (haltung, weicht) {
                _ if ausklang => 1 + u8::from(!weicht),
                (Haltung::Frei, _) => 0,
                (Haltung::ErzwungenerAusklang | Haltung::Losgelassen, true) => 3,
                (Haltung::ErzwungenerAusklang | Haltung::Losgelassen, false) if mehrstimmig => 4,
                (Haltung::Sustain, true) => 5,
                (Haltung::Gehalten, true) => 6,
                (Haltung::ErzwungenerAusklang | Haltung::Losgelassen, false) => {
                    super::livebudget::RANG_LOS
                }
                (Haltung::Sustain, false) => 8,
                (Haltung::Gehalten, false) => 9,
            }
        }
        let haupt = self
            .haupt
            .iter()
            .take(self.belegte_bis)
            .enumerate()
            .map(|(i, s)| (i, s, 1u8));
        let ausklang = self
            .ausklang
            .iter()
            .take(self.ausklang_bis)
            .enumerate()
            .map(|(i, s)| (i, s, 2u8));
        for (index, stimme, art) in haupt.chain(ausklang) {
            if !stimme.belegt() {
                continue;
            }
            let Some(platz) = liste.get_mut(n) else {
                break;
            };
            let weicht = stimme.weicht();
            let still = stumm & 1u64.checked_shl(u32::from(stimme.spur)).unwrap_or(0) != 0;
            *platz = super::livebudget::Kandidat {
                jung: !weicht && !still && u64::from(stimme.alter) < schutz,
                rang: if still {
                    super::livebudget::RANG_STUMM
                } else {
                    rang(art == 2, stimme.haltung, weicht, stimme.ist_mehrstimmig())
                },
                pegel: stimme.letzter_betrag,
                alter: u64::from(stimme.alter),
                einheiten: stimme.gewicht,
                art,
                index: index as u8,
            };
            n += 1;
        }
        n
    }

    /// Die Spur einer belegten Instanz, gefragt vor ihrer Abgabe.
    pub(super) fn live_spur(&self, haupt: bool, index: usize) -> Option<usize> {
        let stimme = if haupt {
            self.haupt.get(index)
        } else {
            self.ausklang.get(index)
        };
        stimme.filter(|s| s.belegt()).map(|s| usize::from(s.spur))
    }

    /// Gibt eine Instanz ab: Ihr letzter Wert klingt über die weiche Blende aus, der Platz wird frei. `haupt` wählt
    /// die Bank.
    pub(super) fn live_abgeben(&mut self, haupt: bool, index: usize) -> bool {
        let stimme = if haupt {
            self.haupt.get_mut(index)
        } else {
            self.ausklang.get_mut(index)
        };
        let Some(stimme) = stimme else {
            return false;
        };
        if !stimme.belegt() {
            return false;
        }
        // Ein Wert unter −80 dBFS braucht keine Blende (`livebudget::HALTWERT_MIN`): sonst hielte ein Überlaststoß je
        // Spur eine Blende und damit den ganzen Kanalzug acht Millisekunden lang wach. Die lautere Seite entscheidet;
        // bei einer Monostimme sind beide gleich.
        let rest = (stimme.gerendert
            && stimme.letzter_wert.abs().max(stimme.letzter_wert_r.abs())
                >= super::livebudget::HALTWERT_MIN)
            .then_some((
                usize::from(stimme.spur),
                stimme.letzter_wert,
                stimme.letzter_wert_r,
            ));
        let einheiten = u32::from(stimme.gewicht);
        Self::leere_stimme(stimme);
        if haupt {
            self.zahl_haupt = self.zahl_haupt.saturating_sub(einheiten);
        } else {
            self.zahl_ausklang = self.zahl_ausklang.saturating_sub(einheiten);
        }
        if let Some((spur, wert, wert_r)) = rest {
            self.store_live_tail(spur, wert, wert_r);
        }
        self.kuerze_grenzen();
        true
    }

    /// Schließt die Lücken beider Bänke nach einer Abgabe: belegte Plätze vom Ende in freie Plätze davor. Die
    /// Renderschleifen laufen bis zur höchsten belegten Stelle. Jede Stimme behält ihre Leitung (der Tausch nimmt sie
    /// mit); nur die Platznummer ändert sich, und die adressiert niemand — Note-Offs suchen die Kennung.
    pub(super) fn verdichten(&mut self) {
        Self::verdichte_bank(&mut self.haupt, &mut self.belegte_bis);
        Self::verdichte_bank(&mut self.ausklang, &mut self.ausklang_bis);
    }

    fn verdichte_bank(bank: &mut [PolyStimme], bis: &mut usize) {
        let mut ende = (*bis).min(bank.len());
        let mut frei = 0;
        loop {
            while frei < ende && bank.get(frei).is_some_and(PolyStimme::belegt) {
                frei += 1;
            }
            while ende > frei && !bank.get(ende - 1).is_some_and(PolyStimme::belegt) {
                ende -= 1;
            }
            if frei + 1 >= ende {
                break;
            }
            bank.swap(frei, ende - 1);
        }
        *bis = ende;
    }

    /// Nur Tests: ob die Instanz mit dieser Kennung noch einen Hauptplatz hält.
    #[cfg(test)]
    pub(super) fn instanz_belegt_fuer_test(&self, id: NotenInstanzId) -> bool {
        self.finde_id(id).is_some()
    }

    /// Mehrere Reste derselben Spur addieren sich kontinuierlich: Der neue Rest beginnt bei dem, was der alte in
    /// diesem Augenblick ausgab.
    ///
    /// Je Seite ein Haltewert, eine Rampe für beide: Eine Monostimme gibt zweimal denselben Wert, und beide Seiten
    /// bleiben Bit für Bit gleich.
    pub(super) fn store_live_tail(&mut self, spur: usize, wert: f32, wert_r: f32) {
        if let (Some(rest), Some(rest_r), Some(rampe)) = (
            self.live_rest.get_mut(spur),
            self.live_rest_r.get_mut(spur),
            self.live_rest_rampe.get_mut(spur),
        ) {
            let alt = weich(*rampe);
            *rest = *rest * alt + wert;
            *rest_r = *rest_r * alt + wert_r;
            *rampe = 1.0;
            self.live_rest_bits |= 1u64.checked_shl(spur as u32).unwrap_or(0);
        }
    }

    #[cfg(test)]
    pub(super) fn owned_instanzprobe(&self) -> super::OwnedInstanzprobe {
        let haupt = &self.haupt[..self.belegte_bis];
        let ausklang = &self.ausklang[..self.ausklang_bis];
        super::OwnedInstanzprobe {
            haupt: self.aktive_stimmen() as u64,
            ausklang: self.aktive_ausklaenge() as u64,
            hoerbar_haupt: haupt
                .iter()
                .filter(|s| s.belegt() && s.letzter_betrag > 0.0)
                .count() as u64,
            hoerbar_ausklang: ausklang
                .iter()
                .filter(|s| s.belegt() && s.letzter_betrag > 0.0)
                .count() as u64,
            gleitend: haupt
                .iter()
                .filter(|s| s.belegt() && s.gleit_rest > 0)
                .count() as u64,
            sample_rufe_haupt: self.owned_sample_rufe[0],
            sample_rufe_ausklang: self.owned_sample_rufe[1],
            hoerbare_rufe_haupt: self.owned_sample_rufe[2],
            hoerbare_rufe_ausklang: self.owned_sample_rufe[3],
        }
    }

    fn aktive_ausklaenge(&self) -> usize {
        self.ausklang[..self.ausklang_bis]
            .iter()
            .filter(|stimme| stimme.belegt())
            .count()
    }

    /// Reuse every prepared window, even if the second window or pair kernel is absent.
    #[inline]
    fn sample_paar(
        clips: &[Clip],
        x: &mut PolyStimme,
        y: &mut PolyStimme,
    ) -> (Option<f32>, Option<f32>, bool) {
        if !x.belegt() || !y.belegt() {
            return (None, None, false);
        }
        let (sx, sy) = (usize::from(x.spur), usize::from(y.spur));
        if sx >= MAX_STIMMEN || sy >= MAX_STIMMEN {
            return (None, None, false);
        }
        let (Some(cx), Some(cy)) = (clips.get(sx), clips.get(sy)) else {
            return (None, None, false);
        };
        let (Stimmenquelle::Sample(x), Stimmenquelle::Sample(y)) = (&mut x.quelle, &mut y.quelle)
        else {
            return (None, None, false);
        };
        let Some(x) = cx.mono_fenster_fuer(x) else {
            return (None, None, false);
        };
        let Some(y) = cy.mono_fenster_fuer(y) else {
            return (Some(x.wert()), None, false);
        };
        if let Some(roh) = x.paar(&y) {
            (Some(roh[0]), Some(roh[1]), true)
        } else {
            (Some(x.wert()), Some(y.wert()), false)
        }
    }

    #[cfg(test)]
    pub(super) fn naechste_summen_mit_gain_einzelreferenz(
        &mut self,
        clips: &[Clip],
        summen: &mut [f32; MAX_STIMMEN],
        mut gain: Option<&mut StereoStimmenAbgriff<'_>>,
    ) {
        if self.ruht() {
            return;
        }
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if !stimme.belegt() {
                continue;
            }
            let spur = usize::from(stimme.spur);
            if spur >= clips.len() || spur >= MAX_STIMMEN {
                Self::leere_stimme(stimme);
                continue;
            }
            #[cfg(test)]
            let owned_sample = stimme.ist_sample();
            #[cfg(test)]
            if owned_sample {
                self.owned_sample_rufe[0] += 1;
            }
            let leitung = leitung_mut(&mut self.leitungen, usize::from(stimme.leitung));
            let aus = if let Some(g) = gain.as_mut() {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => {
                        let w = klang.naechstes(leitung);
                        (w, w)
                    }
                    Stimmenquelle::Sample(sample) => clips[spur].naechstes_stereo_fuer(sample),
                    Stimmenquelle::Leer => (0.0, 0.0),
                };
                let id = stimme.id;
                let faktor = stimme.nach_sample(1.0);
                let stereo = (roh.0 * faktor, roh.1 * faktor);
                stimme.letzter_betrag = stereo.0.abs().max(stereo.1.abs());
                id.map_or(0.0, |id| g(id, spur, stereo))
            } else {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => klang.naechstes(leitung),
                    Stimmenquelle::Sample(sample) => clips[spur].naechstes_fuer(sample),
                    Stimmenquelle::Leer => 0.0,
                };
                stimme.nach_sample(roh)
            };
            #[cfg(test)]
            if owned_sample && stimme.letzter_betrag > 0.0 {
                self.owned_sample_rufe[2] += 1;
            }
            if aus != 0.0 {
                summen[spur] += aus;
            }
            if stimme.belegt() && stimme.quelle.ruht() {
                Self::leere_stimme(stimme);
            }
        }
        for stimme in self.ausklang.iter_mut().take(self.ausklang_bis) {
            if !stimme.belegt() {
                continue;
            }
            let spur = usize::from(stimme.spur);
            if spur >= clips.len() || spur >= MAX_STIMMEN {
                Self::leere_stimme(stimme);
                continue;
            }
            #[cfg(test)]
            let owned_sample = stimme.ist_sample();
            #[cfg(test)]
            if owned_sample {
                self.owned_sample_rufe[1] += 1;
            }
            let leitung = leitung_mut(&mut self.leitungen, usize::from(stimme.leitung));
            let aus = if let Some(g) = gain.as_mut() {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => {
                        let w = klang.naechstes(leitung);
                        (w, w)
                    }
                    Stimmenquelle::Sample(sample) => clips[spur].naechstes_stereo_fuer(sample),
                    Stimmenquelle::Leer => (0.0, 0.0),
                };
                let id = stimme.id;
                let faktor = stimme.nach_sample(1.0);
                let stereo = (roh.0 * faktor, roh.1 * faktor);
                stimme.letzter_betrag = stereo.0.abs().max(stereo.1.abs());
                id.map_or(0.0, |id| g(id, spur, stereo))
            } else {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => klang.naechstes(leitung),
                    Stimmenquelle::Sample(sample) => clips[spur].naechstes_fuer(sample),
                    Stimmenquelle::Leer => 0.0,
                };
                stimme.nach_sample(roh)
            };
            #[cfg(test)]
            if owned_sample && stimme.letzter_betrag > 0.0 {
                self.owned_sample_rufe[3] += 1;
            }
            if aus != 0.0 {
                summen[spur] += aus;
            }
            if stimme.belegt() && stimme.quelle.ruht() {
                Self::leere_stimme(stimme);
            }
        }
        self.kuerze_grenzen();
    }

    /// `summen` liegt beim Aufrufer auf dem Stack; dieser Pfad allokiert nicht.
    ///
    /// Gibt die Spurmaske zurück. Sie entsteht im ohnehin laufenden Renderdurchlauf.
    #[cfg(test)]
    #[inline]
    pub(super) fn naechste_summen(
        &mut self,
        clips: &[Clip],
        summen: &mut [f32; MAX_STIMMEN],
    ) -> u64 {
        self.naechste_summen_mit_gain(clips, summen, None)
    }
    /// Nur Tests: wie [`Self::naechste_summen`], mit Abgriff.
    #[cfg(test)]
    #[inline]
    pub(super) fn naechste_summen_mit_gain(
        &mut self,
        clips: &[Clip],
        summen: &mut [f32; MAX_STIMMEN],
        gain: Option<&mut StereoStimmenAbgriff<'_>>,
    ) -> u64 {
        let mut rechts = [0.0; MAX_STIMMEN];
        self.naechste_summen_stereo_mit_gain(clips, summen, &mut rechts, gain)
    }
    /// Eine Monostimme addiert denselben Wert in beide Felder. Nur eine Stereostimme
    /// ([`Klangzustand::ist_stereo`]) rechnet zwei Seiten.
    #[inline]
    pub(super) fn naechste_summen_stereo(
        &mut self,
        clips: &[Clip],
        summen: &mut [f32; MAX_STIMMEN],
        summen_r: &mut [f32; MAX_STIMMEN],
    ) -> u64 {
        self.naechste_summen_stereo_mit_gain(clips, summen, summen_r, None)
    }
    /// Nur der vorbereitete Arrangementworker gibt einen Instanz-Hüllwert an.
    /// Dieselben Stimmen und Chokes laufen weiter; Live benutzt exakt None.
    #[inline]
    pub(super) fn naechste_summen_stereo_mit_gain(
        &mut self,
        clips: &[Clip],
        summen: &mut [f32; MAX_STIMMEN],
        summen_r: &mut [f32; MAX_STIMMEN],
        mut gain: Option<&mut StereoStimmenAbgriff<'_>>,
    ) -> u64 {
        if self.ruht() {
            self.zahl_haupt = 0;
            self.zahl_ausklang = 0;
            return 0;
        }
        let mut zahl_haupt = 0u32;
        let mut zahl_ausklang = 0u32;
        // Ohne Schieben über die Wortbreite: Eine Spur jenseits von 63 setzt kein fremdes Bit.
        let mut spurmaske = self.live_rest_bits;
        // Borrow and convolve at most two voices at once; 256B PCM results, not 64 descriptors. Die Ergebnisse liegen in
        // `self.paar_roh` statt in einem je Frame genullten Stapelfeld (Grundlast).
        let mut haupt_maske = 0u64;
        let mut ausklang_maske = 0u64;
        if gain.is_none() {
            for (i, (x, y)) in self
                .haupt
                .iter_mut()
                .take(self.belegte_bis)
                .zip(self.ausklang.iter_mut().take(self.ausklang_bis))
                .take(MAX_POLY_STIMMEN)
                .enumerate()
            {
                let (links, rechts, _gepaart) = Self::sample_paar(clips, x, y);
                if let Some(roh) = links {
                    self.paar_roh[i][0] = roh;
                    haupt_maske |= 1u64 << i;
                }
                if let Some(roh) = rechts {
                    self.paar_roh[i][1] = roh;
                    ausklang_maske |= 1u64 << i;
                }
                #[cfg(test)]
                if _gepaart {
                    self.owned_sample_paare[0] += 1;
                    self.owned_sample_paare[1] += 1;
                }
            }
        }
        for (index, stimme) in self.haupt.iter_mut().take(self.belegte_bis).enumerate() {
            if !stimme.belegt() {
                continue;
            }
            spurmaske |= 1u64.checked_shl(u32::from(stimme.spur)).unwrap_or(0);
            let spur = usize::from(stimme.spur);
            if spur >= clips.len() || spur >= MAX_STIMMEN {
                Self::leere_stimme(stimme);
                continue;
            }
            #[cfg(test)]
            let owned_sample = stimme.ist_sample();
            #[cfg(test)]
            if owned_sample {
                self.owned_sample_rufe[0] += 1;
            }
            let leitung = leitung_mut(&mut self.leitungen, usize::from(stimme.leitung));
            let (aus, aus_r) = if let Some(g) = gain.as_mut() {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => {
                        klang.naechstes_stereo_aus(leitung, &clips[spur])
                    }
                    Stimmenquelle::Sample(sample) => clips[spur].naechstes_stereo_fuer(sample),
                    Stimmenquelle::Leer => (0.0, 0.0),
                };
                let id = stimme.id;
                let faktor = stimme.nach_sample(1.0);
                let stereo = (roh.0 * faktor, roh.1 * faktor);
                stimme.letzter_betrag = stereo.0.abs().max(stereo.1.abs());
                let mono = id.map_or(0.0, |id| g(id, spur, stereo));
                (mono, mono)
            } else if let Some(roh) = stimme.quelle.seiten(leitung, &clips[spur]) {
                // Die Stereostimme und das Stereo-Sample: beide Seiten durch dieselbe Stimmenhülle.
                // `nach_sample(1.0)` gibt den Faktor dieses Frames und führt Alter, Blenden und Gleiten genau einmal
                // fort; der letzte Wert je Seite hält die Blende einer abgegebenen Stimme klickfrei.
                let faktor = stimme.nach_sample(1.0);
                let stereo = (roh.0 * faktor, roh.1 * faktor);
                stimme.letzter_betrag = stereo.0.abs().max(stereo.1.abs());
                stimme.letzter_wert = stereo.0;
                stimme.letzter_wert_r = stereo.1;
                stereo
            } else {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => klang.naechstes(leitung),
                    Stimmenquelle::Sample(sample) => {
                        if index < MAX_POLY_STIMMEN && haupt_maske & (1u64 << index) != 0 {
                            clips[spur].naechstes_fuer_mit_roh(sample, self.paar_roh[index][0])
                        } else {
                            clips[spur].naechstes_fuer(sample)
                        }
                    }
                    Stimmenquelle::Leer => 0.0,
                };
                let mono = stimme.nach_sample(roh);
                (mono, mono)
            };
            #[cfg(test)]
            if owned_sample && stimme.letzter_betrag > 0.0 {
                self.owned_sample_rufe[2] += 1;
            }
            if aus != 0.0 {
                summen[spur] += aus;
            }
            if aus_r != 0.0 {
                summen_r[spur] += aus_r;
            }
            if stimme.belegt() && stimme.quelle.ruht() {
                Self::leere_stimme(stimme);
            }
            // Die Zahl des Livebudgets im selben Durchgang: belegt nach diesem Frame, jede mit ihrem Gewicht.
            zahl_haupt += u32::from(stimme.belegt()) * u32::from(stimme.gewicht);
        }
        for (index, stimme) in self.ausklang.iter_mut().take(self.ausklang_bis).enumerate() {
            if !stimme.belegt() {
                continue;
            }
            spurmaske |= 1u64.checked_shl(u32::from(stimme.spur)).unwrap_or(0);
            let spur = usize::from(stimme.spur);
            if spur >= clips.len() || spur >= MAX_STIMMEN {
                Self::leere_stimme(stimme);
                continue;
            }
            #[cfg(test)]
            let owned_sample = stimme.ist_sample();
            #[cfg(test)]
            if owned_sample {
                self.owned_sample_rufe[1] += 1;
            }
            let leitung = leitung_mut(&mut self.leitungen, usize::from(stimme.leitung));
            let (aus, aus_r) = if let Some(g) = gain.as_mut() {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => {
                        klang.naechstes_stereo_aus(leitung, &clips[spur])
                    }
                    Stimmenquelle::Sample(sample) => clips[spur].naechstes_stereo_fuer(sample),
                    Stimmenquelle::Leer => (0.0, 0.0),
                };
                let id = stimme.id;
                let faktor = stimme.nach_sample(1.0);
                let stereo = (roh.0 * faktor, roh.1 * faktor);
                stimme.letzter_betrag = stereo.0.abs().max(stereo.1.abs());
                let mono = id.map_or(0.0, |id| g(id, spur, stereo));
                (mono, mono)
            } else if let Some(roh) = stimme.quelle.seiten(leitung, &clips[spur]) {
                // Die Stereostimme und das Stereo-Sample: beide Seiten durch dieselbe Stimmenhülle.
                // `nach_sample(1.0)` gibt den Faktor dieses Frames und führt Alter, Blenden und Gleiten genau einmal
                // fort; der letzte Wert je Seite hält die Blende einer abgegebenen Stimme klickfrei.
                let faktor = stimme.nach_sample(1.0);
                let stereo = (roh.0 * faktor, roh.1 * faktor);
                stimme.letzter_betrag = stereo.0.abs().max(stereo.1.abs());
                stimme.letzter_wert = stereo.0;
                stimme.letzter_wert_r = stereo.1;
                stereo
            } else {
                let roh = match &mut stimme.quelle {
                    Stimmenquelle::Klang(klang) => klang.naechstes(leitung),
                    Stimmenquelle::Sample(sample) => {
                        if index < MAX_POLY_STIMMEN && ausklang_maske & (1u64 << index) != 0 {
                            clips[spur].naechstes_fuer_mit_roh(sample, self.paar_roh[index][1])
                        } else {
                            clips[spur].naechstes_fuer(sample)
                        }
                    }
                    Stimmenquelle::Leer => 0.0,
                };
                let mono = stimme.nach_sample(roh);
                (mono, mono)
            };
            #[cfg(test)]
            if owned_sample && stimme.letzter_betrag > 0.0 {
                self.owned_sample_rufe[3] += 1;
            }
            if aus != 0.0 {
                summen[spur] += aus;
            }
            if aus_r != 0.0 {
                summen_r[spur] += aus_r;
            }
            if stimme.belegt() && stimme.quelle.ruht() {
                Self::leere_stimme(stimme);
            }
            zahl_ausklang += u32::from(stimme.belegt()) * u32::from(stimme.gewicht);
        }
        self.zahl_haupt = zahl_haupt;
        self.zahl_ausklang = zahl_ausklang;
        let mut rest = self.live_rest_bits;
        let schritt = 1.0 / self.ausklang_frames.max(1) as f32;
        while rest != 0 {
            let i = rest.trailing_zeros() as usize;
            let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
            rest &= rest - 1;
            if let (Some(wert), Some(wert_r), Some(rampe), Some(summe), Some(summe_r)) = (
                self.live_rest.get_mut(i),
                self.live_rest_r.get_mut(i),
                self.live_rest_rampe.get_mut(i),
                summen.get_mut(i),
                summen_r.get_mut(i),
            ) {
                let blende = weich(*rampe);
                *summe += *wert * blende;
                *summe_r += *wert_r * blende;
                *rampe = (*rampe - schritt).max(0.0);
                if *rampe == 0.0 {
                    *wert = 0.0;
                    *wert_r = 0.0;
                    self.live_rest_bits &= !bit;
                }
            }
        }
        self.kuerze_grenzen();
        spurmaske
    }

    #[inline]
    fn finde_id(&self, id: NotenInstanzId) -> Option<usize> {
        self.haupt[..self.belegte_bis]
            .iter()
            .position(|stimme| stimme.belegt() && stimme.id == Some(id))
    }

    fn letzte_note(&self, spur: usize) -> Option<u8> {
        self.haupt[..self.belegte_bis]
            .iter()
            .filter(|stimme| stimme.belegt() && usize::from(stimme.spur) == spur)
            .max_by_key(|stimme| stimme.start_reihenfolge)
            .map(|stimme| stimme.note)
    }

    fn spur_in_ausklang(&mut self, spur: usize, frames: u32) {
        // Feste Obergrenze; nach jedem Verschieben wird derselbe Index leer
        // und kann ohne Iteratorinvalidierung erneut betrachtet werden.
        for i in 0..self.belegte_bis {
            if self.haupt[i].belegt() && usize::from(self.haupt[i].spur) == spur {
                self.in_ausklang(i, frames);
            }
        }
    }

    fn in_ausklang(&mut self, haupt_index: usize, frames: u32) {
        if haupt_index >= self.haupt.len() || !self.haupt[haupt_index].belegt() {
            return;
        }
        // Die Ausklangbank ist ganz verfügbar: Das Livebudget teilt keine Bankplätze zu, es gibt Stimmen über
        // `live_abgeben` ab. Eine Mono-, Legato- oder Gleitübergabe und ein Poolklau klingen mit ihrer eigenen Hülle
        // aus.
        let ziel = self
            .ausklang
            .iter()
            .position(|stimme| !stimme.belegt())
            .unwrap_or_else(|| self.waehle_ausklang_opfer());
        let freie_leitung = self.ausklang[ziel].leitung;
        let alte_leitung = self.haupt[haupt_index].leitung;
        let mut alt = core::mem::replace(
            &mut self.haupt[haupt_index],
            PolyStimme::leer(usize::from(freie_leitung)),
        );
        alt.leitung = alte_leitung;
        let _ = alt.erzwinge_ausklang(frames, self.kosinus_frames);
        self.ausklang[ziel] = alt;
        self.ausklang_bis = self.ausklang_bis.max(ziel + 1);
    }

    /// `deckel` begrenzt das Spurlimit zusätzlich (`Merkmale::poly_deckel` einer Gerätestimme); `u16::MAX` lässt es.
    fn spur_limit_opfer(&self, spur: usize, deckel: u16) -> Option<usize> {
        let mut zahl = 0usize;
        let mut bestes: Option<usize> = None;
        for (i, stimme) in self.haupt.iter().enumerate() {
            if stimme.belegt() && usize::from(stimme.spur) == spur {
                zahl += 1;
                if bestes.is_none_or(|alt| Self::ist_besseres_opfer(stimme, &self.haupt[alt])) {
                    bestes = Some(i);
                }
            }
        }
        if zahl >= usize::from(self.spur_limit[spur].min(deckel)) {
            bestes
        } else {
            None
        }
    }

    fn waehle_opfer(&self) -> usize {
        let mut bestes = 0;
        for i in 1..self.haupt.len() {
            if Self::ist_besseres_opfer(&self.haupt[i], &self.haupt[bestes]) {
                bestes = i;
            }
        }
        bestes
    }

    fn ist_besseres_opfer(a: &PolyStimme, b: &PolyStimme) -> bool {
        // Der Chor weicht jedem fremden Ton; innerhalb einer Spur ändert das nichts.
        let (aw, bw) = (a.weicht(), b.weicht());
        if aw != bw {
            return aw;
        }
        fn rang(haltung: Haltung) -> u8 {
            match haltung {
                Haltung::Frei => 0,
                Haltung::ErzwungenerAusklang | Haltung::Losgelassen => 1,
                Haltung::Sustain => 2,
                Haltung::Gehalten => 3,
            }
        }
        let ar = rang(a.haltung);
        let br = rang(b.haltung);
        ar < br
            || (ar == br
                && (a.letzter_betrag < b.letzter_betrag
                    || (a.letzter_betrag == b.letzter_betrag
                        && (a.start_reihenfolge < b.start_reihenfolge
                            || (a.start_reihenfolge == b.start_reihenfolge
                                && (a.kennung_generation < b.kennung_generation
                                    || (a.kennung_generation == b.kennung_generation
                                        && a.note < b.note)))))))
    }

    fn waehle_ausklang_opfer(&self) -> usize {
        let mut bestes = 0;
        for i in 1..self.ausklang.len() {
            let a = &self.ausklang[i];
            let b = &self.ausklang[bestes];
            if a.ausblend_gain < b.ausblend_gain
                || (a.ausblend_gain == b.ausblend_gain
                    && (a.letzter_betrag < b.letzter_betrag
                        || (a.letzter_betrag == b.letzter_betrag
                            && a.start_reihenfolge < b.start_reihenfolge)))
            {
                bestes = i;
            }
        }
        bestes
    }

    fn raeume_ruhende_haupt(&mut self) {
        for stimme in self.haupt.iter_mut().take(self.belegte_bis) {
            if stimme.belegt() && stimme.quelle.ruht() {
                Self::leere_stimme(stimme);
            }
        }
        self.kuerze_grenzen();
    }

    fn kuerze_grenzen(&mut self) {
        while self.belegte_bis > 0 && !self.haupt[self.belegte_bis - 1].belegt() {
            self.belegte_bis -= 1;
        }
        while self.ausklang_bis > 0 && !self.ausklang[self.ausklang_bis - 1].belegt() {
            self.ausklang_bis -= 1;
        }
    }

    #[inline]
    fn leere_stimme(stimme: &mut PolyStimme) {
        let leitung = stimme.leitung;
        *stimme = PolyStimme::leer(usize::from(leitung));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sequenzer::{Klangart, Sequenzer, Stimme};
    use crate::decode::{GeteilterTrack, TrackPuffer};
    use std::sync::Arc;

    const FS: f32 = 48_000.0;

    fn id(event: u32) -> NotenInstanzId {
        NotenInstanzId {
            generation: 7,
            container: 11,
            event,
            occurrence: 0,
            loop_iteration: 0,
            sub_index: 0,
            reserved: 0,
        }
    }

    fn sample(frames: usize, wert: f32) -> GeteilterTrack {
        Arc::new(TrackPuffer::fuer_test(
            vec![wert; frames].into_boxed_slice(),
            1,
            FS as u32,
            frames,
        ))
    }

    fn haltung(seq: &Sequenzer, gesucht: NotenInstanzId) -> Option<Haltung> {
        seq.instanzstimmen.haupt[..seq.instanzstimmen.belegte_bis]
            .iter()
            .find(|stimme| stimme.id == Some(gesucht))
            .map(|stimme| stimme.haltung)
    }

    fn pad() -> Sequenzer {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_klang(Stimme::Bass, Klangart::Pad);
        seq
    }

    /// Ab Werk klingt alles aus, eine andere Spur immer, und was gleichzeitig angeschlagen ist, bleibt.
    #[test]
    fn daempfen_nimmt_nur_den_nachklang_der_spur() {
        use crate::audio::klangbank::{self, BankKennung};
        use crate::audio::sequenzer::geraete::{GeraeteStimme, param_index, vorgaben};
        klangbank::wuensche(BankKennung::Schlagwerk);
        let clips: Vec<Clip> = (0..MAX_STIMMEN).map(|_| Clip::default()).collect();
        let vorlage = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
        // Wie viele Stimmen eine Zehntelsekunde nach dem zweiten Schlag noch klingen.
        let klingen = |daempfen: f32, andere_spur: usize, abstand: usize| -> usize {
            let mut werte = vorgaben(GeraeteStimme::BankPoly);
            for (kennung, wert) in [
                ("sample.bank", 6.0),
                ("sample.hit", 25.0),
                ("sample.choke", daempfen),
                ("amp.sustain", 1.0),
            ] {
                let i = param_index(GeraeteStimme::BankPoly, kennung).expect(kennung);
                werte[usize::from(i)] = wert;
            }
            let mut pool = Stimmenverwaltung::neu(FS);
            let schlag = |pool: &mut Stimmenverwaltung, spur: usize, nr: u32| {
                pool.starte_geraet(
                    spur,
                    id(nr),
                    36,
                    100,
                    NotenDauer::Gate,
                    vorlage,
                    &werte,
                    nr,
                    Metallquelle::OHNE,
                )
                .expect("Platz");
            };
            let spiele = |pool: &mut Stimmenverwaltung, frames: usize| {
                for _ in 0..frames {
                    let mut summen = [0.0f32; MAX_STIMMEN];
                    let _ = pool.naechste_summen(&clips, &mut summen);
                }
            };
            schlag(&mut pool, 3, 1);
            spiele(&mut pool, abstand);
            schlag(&mut pool, andere_spur, 2);
            spiele(&mut pool, 7_200);
            pool.haupt[..pool.belegte_bis]
                .iter()
                .filter(|s| s.belegt())
                .count()
        };
        assert_eq!(klingen(0.0, 3, 4_800), 2, "ab Werk klingt der erste aus");
        assert_eq!(klingen(1.0, 3, 4_800), 1, "der erste ist gedämpft");
        assert_eq!(klingen(1.0, 4, 4_800), 2, "eine andere Spur bleibt");
        assert_eq!(klingen(1.0, 3, 0), 2, "zwei Schläge zugleich bleiben");
    }

    #[test]
    fn ein_gleitender_akkord_bleibt_mehrstimmig() {
        use crate::audio::klangbank::{self, BankKennung};
        use crate::audio::sequenzer::geraete::{GeraeteStimme, param_index, vorgaben};
        const SPUR: usize = 3;
        klangbank::wuensche(BankKennung::Chor);
        let clips: Vec<Clip> = (0..MAX_STIMMEN).map(|_| Clip::default()).collect();
        let vorlage = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
        let mut werte = vorgaben(GeraeteStimme::BankPoly);
        let gleiten = param_index(GeraeteStimme::BankPoly, "glide.seconds").expect("Gleiten");
        werte[usize::from(gleiten)] = 0.1;
        let mut pool = Stimmenverwaltung::neu(FS);
        let mut event = 0u32;
        let mut akkord = |pool: &mut Stimmenverwaltung, toene: &[u8]| {
            for note in toene {
                event += 1;
                assert!(
                    pool.starte_geraet(
                        SPUR,
                        id(event),
                        *note,
                        100,
                        NotenDauer::Gate,
                        vorlage,
                        &werte,
                        event,
                        Metallquelle::OHNE,
                    )
                    .is_some()
                );
            }
        };
        let gehalten = |pool: &Stimmenverwaltung| -> Vec<u8> {
            let mut toene: Vec<u8> = pool.haupt[..pool.belegte_bis]
                .iter()
                .filter(|s| s.belegt() && s.haltung == Haltung::Gehalten)
                .map(|s| s.note)
                .collect();
            toene.sort_unstable();
            toene
        };
        let spiele = |pool: &mut Stimmenverwaltung| {
            for _ in 0..9_600 {
                let mut summen = [0.0f32; MAX_STIMMEN];
                let _ = pool.naechste_summen(&clips, &mut summen);
            }
        };
        akkord(&mut pool, &[61, 66, 70]);
        assert_eq!(gehalten(&pool), [61, 66, 70], "der erste Akkord");
        spiele(&mut pool);
        akkord(&mut pool, &[62, 66, 71]);
        assert_eq!(gehalten(&pool), [62, 66, 71], "der zweite Akkord");
        // Die Note-Offs des ersten Akkords treffen niemanden mehr: Er ist im zweiten aufgegangen.
        for alt in 1..=3 {
            assert!(!pool.beende(id(alt)));
        }
        spiele(&mut pool);
        assert_eq!(gehalten(&pool), [62, 66, 71]);
        // Ein Ton mehr im nächsten Akkord setzt neu ein, und jede Note lässt sich einzeln loslassen.
        akkord(&mut pool, &[62, 65, 71, 74]);
        assert_eq!(gehalten(&pool), [62, 65, 71, 74]);
        assert!(pool.beende(id(8)));
        assert_eq!(gehalten(&pool), [62, 71, 74]);
        // Gemeinsame Töne behalten ihre Stimme, gleich in welcher Reihenfolge der neue Akkord kommt.
        let platz = |pool: &Stimmenverwaltung, note: u8| {
            pool.haupt[..pool.belegte_bis]
                .iter()
                .position(|s| s.belegt() && s.haltung == Haltung::Gehalten && s.note == note)
        };
        let folgen = [[57u8, 60, 64], [60, 57, 64], [64, 60, 57]];
        for (runde, folge) in folgen.iter().enumerate() {
            let mut pool = Stimmenverwaltung::neu(FS);
            akkord(&mut pool, &[60, 64, 67]);
            spiele(&mut pool);
            let liegt = [platz(&pool, 60), platz(&pool, 64)];
            assert!(liegt.iter().all(Option::is_some));
            akkord(&mut pool, folge);
            assert_eq!(gehalten(&pool), [57, 60, 64], "{folge:?}");
            assert_eq!([platz(&pool, 60), platz(&pool, 64)], liegt, "{folge:?}");
            spiele(&mut pool);
            assert_eq!(gehalten(&pool), [57, 60, 64], "{folge:?}");
            // Zehn Noten sind schon gezählt, jede Runde bringt sechs.
            for (stelle, note) in folge.iter().enumerate() {
                assert!(pool.beende(id((14 + 6 * runde + stelle) as u32)), "{note}");
                assert!(!gehalten(&pool).contains(note), "{note} in {folge:?}");
            }
            assert!(gehalten(&pool).is_empty(), "{folge:?}");
        }
    }

    #[test]
    fn freie_instanznoten_behalten_den_ganzen_midi_umfang() {
        let mut clip = Clip::default();
        let _ = clip.setze(Some(sample(256, 0.25)), f64::from(FS));
        for (event, note) in [0, 23, 60, 73, 127].into_iter().enumerate() {
            let mut pool = Stimmenverwaltung::neu(FS);
            assert!(
                pool.starte(
                    0,
                    id(event as u32),
                    note,
                    100,
                    NotenDauer::Gate,
                    Klangzustand::Stumm,
                    &clip
                )
                .is_some()
            );
            assert_eq!(
                pool.letzte_note(0),
                Some(note),
                "MIDI {note} darf nicht auf Legacy 24..60 klemmen"
            );
        }
    }

    #[test]
    fn sample_glide_endet_bei_der_grundnote_seines_quellvertrags() {
        let mut clip = Clip::default();
        assert!(
            clip.setze(Some(sample(10000, 0.25)), f64::from(FS))
                .is_none()
        );
        let mut pool = Stimmenverwaltung::neu(FS);
        pool.setze_quellvertrag(0, 48, 8);
        pool.setze_modus(0, StimmenModus::Glide { gleit_frames: 8 });
        assert!(
            pool.starte(
                0,
                id(900),
                48,
                127,
                NotenDauer::OneShot,
                Klangzustand::Stumm,
                &clip
            )
            .is_some()
        );
        assert!(
            pool.starte(
                0,
                id(901),
                60,
                127,
                NotenDauer::OneShot,
                Klangzustand::Stumm,
                &clip
            )
            .is_some()
        );
        let platz = pool.finde_id(id(901)).unwrap();
        // Ein späterer Instrumentvertrag darf die bereits begonnene Note nicht umstimmen.
        pool.setze_quellvertrag(0, 36, 8);
        for _ in 0..8 {
            let voice = &mut pool.haupt[platz];
            let Stimmenquelle::Sample(cursor) = &mut voice.quelle else {
                panic!("Sample erwartet")
            };
            let y = clip.naechstes_fuer(cursor);
            let _ = voice.nach_sample(y);
        }
        assert_eq!(pool.haupt[platz].gleit_rest, 0);
        let Stimmenquelle::Sample(cursor) = &mut pool.haupt[platz].quelle else {
            panic!("Sample erwartet")
        };
        let vorher = cursor.position();
        let _ = clip.naechstes_fuer(cursor);
        assert!(
            ((cursor.position() - vorher) - 2.0).abs() < 1e-12,
            "60 relativ zu gespeicherterGrundnote48 ist genau2fach, nicht4fach relativ zur globalen36"
        );
    }

    /// Drei gleichzeitige Instanzen auf derselben Spur enden einzeln.
    #[test]
    fn c_e_g_enden_einzeln() {
        let mut seq = pad();
        let c = id(1);
        let e = id(2);
        let g = id(3);
        for (kennung, note, staerke) in [(c, 60, 100), (e, 64, 90), (g, 67, 80)] {
            assert!(
                seq.starte_instanz(Stimme::Bass, kennung, note, staerke, NotenDauer::Gate)
                    .is_some()
            );
        }
        assert_eq!(seq.aktive_instanzstimmen(), 3);

        // Ohne Rendern dazwischen gemessen. Der Release des Pad ist
        // kuerzer als 64 Frames; wer erst rendert und dann nachsieht, findet
        // den Platz schon wieder frei und haelt das fuer einen Fehler.
        assert!(seq.beende_instanz(c));
        assert_eq!(haltung(&seq, c), Some(Haltung::Losgelassen));
        assert_eq!(haltung(&seq, e), Some(Haltung::Gehalten));
        assert_eq!(haltung(&seq, g), Some(Haltung::Gehalten));
        assert!(!seq.beende_instanz(c), "C darf nicht ein zweites Mal enden");

        assert!(seq.beende_instanz(e));
        assert_eq!(haltung(&seq, e), Some(Haltung::Losgelassen));
        assert_eq!(haltung(&seq, g), Some(Haltung::Gehalten));

        assert!(seq.beende_instanz(g));
        assert_eq!(haltung(&seq, g), Some(Haltung::Losgelassen));

        // Kontrolle: Nach dem Ausklingen ist der Pool wieder leer — ohne
        // sie sagte der Test nichts darueber, dass die drei je enden.
        for _ in 0..8_000 {
            let _ = seq.naechstes();
        }
        assert_eq!(seq.aktive_instanzstimmen(), 0);
    }

    #[test]
    fn zwei_gleichnamige_noten_enden_getrennt() {
        let mut seq = pad();
        let erste = id(10);
        let zweite = id(11);
        let _ = seq.starte_instanz(Stimme::Bass, erste, 60, 110, NotenDauer::Gate);
        let _ = seq.starte_instanz(Stimme::Bass, zweite, 60, 70, NotenDauer::Gate);
        assert_eq!(seq.aktive_instanzstimmen(), 2);
        assert!(seq.beende_instanz(erste));
        assert_eq!(haltung(&seq, erste), Some(Haltung::Losgelassen));
        assert_eq!(haltung(&seq, zweite), Some(Haltung::Gehalten));
        assert!(seq.beende_instanz(zweite));
    }

    #[test]
    fn dasselbe_sample_hat_zwei_positionen() {
        let mut seq = Sequenzer::neu(FS);
        assert!(
            seq.setze_clip(Stimme::Bass, Some(sample(4_800, 0.25)))
                .is_none()
        );
        let _ = seq.starte_instanz(
            Stimme::Bass,
            id(20),
            crate::audio::sequenzer::BASIS_NOTE,
            127,
            NotenDauer::OneShot,
        );
        for _ in 0..64 {
            let _ = seq.naechstes();
        }
        let _ = seq.starte_instanz(
            Stimme::Bass,
            id(21),
            crate::audio::sequenzer::BASIS_NOTE,
            127,
            NotenDauer::OneShot,
        );
        assert_eq!(seq.aktive_instanzstimmen(), 2);
        let positionen: Vec<f64> = seq.instanzstimmen.haupt[..seq.instanzstimmen.belegte_bis]
            .iter()
            .filter_map(|stimme| match stimme.quelle {
                Stimmenquelle::Sample(sample) => Some(sample.position()),
                _ => None,
            })
            .collect();
        assert_eq!(positionen.len(), 2);
        assert_eq!(positionen[0], 64.0);
        assert_eq!(positionen[1], 0.0);
        let gemeinsam = seq.naechstes();
        assert!(
            gemeinsam > 0.35,
            "zwei unabhaengige 0,25-Samples muessen sich addieren: {gemeinsam}"
        );
        assert!(!seq.beende_instanz(id(20)), "One-shot ignoriert Note-Off");
    }

    #[test]
    fn velocity_bleibt_je_sampleinstanz_erhalten() {
        let mut seq = Sequenzer::neu(FS);
        let _ = seq.setze_clip(Stimme::Bass, Some(sample(4_800, 0.25)));
        let _ = seq.starte_instanz(Stimme::Bass, id(23), 60, 127, NotenDauer::OneShot);
        let _ = seq.starte_instanz(Stimme::Bass, id(24), 60, 64, NotenDauer::OneShot);
        let staerken: Vec<f32> = seq.instanzstimmen.haupt[..seq.instanzstimmen.belegte_bis]
            .iter()
            .filter_map(|stimme| match stimme.quelle {
                Stimmenquelle::Sample(sample) => Some(sample.staerke()),
                _ => None,
            })
            .collect();
        assert_eq!(staerken.len(), 2);
        assert_eq!(staerken[0], 1.0);
        assert!((staerken[1] - 64.0 / 127.0).abs() < f32::EPSILON);
    }

    #[test]
    fn sustainfaehiger_synth_oneshot_findet_selbst_zur_ruhe() {
        let mut seq = pad();
        let einmal = id(22);
        let _ = seq.starte_instanz(Stimme::Bass, einmal, 60, 100, NotenDauer::OneShot);
        assert!(!seq.beende_instanz(einmal), "One-shot ignoriert TriggerOff");
        for _ in 0..300_000 {
            let _ = seq.naechstes();
            if seq.aktive_instanzstimmen() == 0 {
                break;
            }
        }
        assert_eq!(
            seq.aktive_instanzstimmen(),
            0,
            "Pad-One-shot blieb trotz instrumenteigener Dauer dauerhaft gehalten"
        );
    }

    #[test]
    fn zwei_patterninstanzen_und_loopdurchlaeufe_bleiben_eindeutig() {
        let mut seq = pad();
        let a = NotenInstanzId {
            container: 100,
            event: 5,
            loop_iteration: 3,
            ..id(5)
        };
        let b = NotenInstanzId {
            container: 101,
            event: 5,
            loop_iteration: 3,
            ..id(5)
        };
        let lang = NotenInstanzId {
            container: 100,
            event: 6,
            loop_iteration: 2,
            ..id(6)
        };
        let _ = seq.starte_instanz(Stimme::Bass, lang, 67, 100, NotenDauer::Gate);
        for _ in 0..2_000 {
            let _ = seq.naechstes();
        }
        // Der alte Gate-Ton aus Durchlauf 2 bleibt stehen, waehrend
        // Durchlauf 3 zwei Instanzen desselben Pattern-Events startet.
        let _ = seq.starte_instanz(Stimme::Bass, a, 60, 100, NotenDauer::Gate);
        let _ = seq.starte_instanz(Stimme::Bass, b, 64, 100, NotenDauer::Gate);
        assert_eq!(haltung(&seq, lang), Some(Haltung::Gehalten));
        assert!(seq.beende_instanz(a));
        assert_eq!(haltung(&seq, b), Some(Haltung::Gehalten));
        assert!(
            seq.beende_instanz(lang),
            "lange Note bleibt ueber Loopgrenze adressierbar"
        );
        assert!(seq.beende_instanz(b));
    }

    #[test]
    fn stimmenlimit_stiehlt_deterministisch_und_schuetzt_nachfolger() {
        let mut seq = pad();
        let mut erster_griff = None;
        for n in 0..MAX_POLY_STIMMEN {
            let griff = seq
                .starte_instanz(
                    Stimme::Bass,
                    id(n as u32),
                    48 + (n % 24) as u8,
                    100,
                    NotenDauer::Gate,
                )
                .expect("Poolplatz");
            if n == 0 {
                erster_griff = Some(griff);
            }
        }
        assert_eq!(seq.aktive_instanzstimmen(), MAX_POLY_STIMMEN);
        let neu = seq
            .starte_instanz(Stimme::Bass, id(999), 72, 127, NotenDauer::Gate)
            .expect("Steal muss neuen Anschlag annehmen");
        assert_eq!(seq.aktive_instanzstimmen(), MAX_POLY_STIMMEN);
        let alt = erster_griff.expect("erster Griff");
        assert_eq!(
            neu.platz, alt.platz,
            "aelteste gleichlaute Stimme ist Opfer"
        );
        assert_ne!(
            neu.generation, alt.generation,
            "Poolgeneration muss steigen"
        );
        let nachfolger = &seq.instanzstimmen.haupt[usize::from(neu.platz)];
        assert_eq!(nachfolger.einblend_gain, 0.0);
        assert!(
            nachfolger.einblend_schritt > 0.0,
            "die uebernommene Stimme muss geglaettet einblenden"
        );
        assert!(
            !seq.beende_instanz(id(0)),
            "altes Note-Off darf Nachfolger nicht treffen"
        );
        assert_eq!(haltung(&seq, id(999)), Some(Haltung::Gehalten));
        assert!(seq.beende_instanz(id(999)));
    }

    #[test]
    fn sustain_release_generation_und_reset_sind_getrennt() {
        let mut seq = pad();
        let alt = NotenInstanzId {
            generation: 1,
            ..id(30)
        };
        let neu = NotenInstanzId {
            generation: 2,
            ..id(31)
        };
        seq.setze_sustain(Stimme::Bass, true);
        let _ = seq.starte_instanz(Stimme::Bass, alt, 60, 100, NotenDauer::Gate);
        let _ = seq.starte_instanz(Stimme::Bass, neu, 64, 100, NotenDauer::Gate);
        assert!(seq.beende_instanz(alt));
        assert_eq!(haltung(&seq, alt), Some(Haltung::Sustain));
        for _ in 0..1_000 {
            let _ = seq.naechstes();
        }
        assert_eq!(haltung(&seq, alt), Some(Haltung::Sustain));
        seq.setze_sustain(Stimme::Bass, false);
        assert_eq!(haltung(&seq, alt), Some(Haltung::Losgelassen));

        assert_eq!(seq.beende_alle_generation(1), 1);
        assert_eq!(haltung(&seq, neu), Some(Haltung::Gehalten));
        assert_eq!(
            seq.reset_instanzstimmen(),
            1,
            "der bereits ausblendende alte Zeitstand darf seine Rampe nicht neu starten"
        );
        for _ in 0..500 {
            let _ = seq.naechstes();
        }
        assert_eq!(seq.aktive_instanzstimmen(), 0);
    }

    /// Halten ist eine Einstellung der Spur, kein Pedal: Nach einem Sprung oder Stopp gilt sie weiter.
    #[test]
    fn halten_der_spur_ueberlebt_den_transportreset() {
        let mut seq = pad();
        seq.setze_sustain(Stimme::Bass, true);
        let _ = seq.starte_instanz(Stimme::Bass, id(40), 60, 100, NotenDauer::Gate);
        assert_eq!(seq.reset_instanzstimmen(), 1);
        let _ = seq.starte_instanz(Stimme::Bass, id(41), 62, 100, NotenDauer::Gate);
        assert!(seq.beende_instanz(id(41)));
        assert_eq!(haltung(&seq, id(41)), Some(Haltung::Sustain));
        // Kontrolle: Ausschalten loest die gehaltene Note.
        seq.setze_sustain(Stimme::Bass, false);
        assert_eq!(haltung(&seq, id(41)), Some(Haltung::Losgelassen));
    }

    #[test]
    fn mono_haelt_genau_einen_adressierbaren_nachfolger() {
        let mut seq = pad();
        seq.setze_spielweise(Stimme::Bass, StimmenModus::Mono);
        let alt = id(38);
        let neu = id(39);
        let _ = seq.starte_instanz(Stimme::Bass, alt, 48, 80, NotenDauer::Gate);
        for _ in 0..400 {
            let _ = seq.naechstes();
        }
        let _ = seq.starte_instanz(Stimme::Bass, neu, 55, 110, NotenDauer::Gate);
        assert_eq!(seq.aktive_instanzstimmen(), 1);
        assert!(!seq.beende_instanz(alt));
        assert_eq!(haltung(&seq, neu), Some(Haltung::Gehalten));
        assert!(seq.beende_instanz(neu));
    }

    #[test]
    fn legato_uebergabe_bleibt_begrenzt_und_eindeutig() {
        let mut seq = pad();
        seq.setze_spielweise(
            Stimme::Bass,
            StimmenModus::Legato {
                uebergang_frames: 240,
            },
        );
        let _ = seq.starte_instanz(Stimme::Bass, id(40), 48, 127, NotenDauer::Gate);
        for _ in 0..500 {
            let _ = seq.naechstes();
        }
        let vorher = seq.naechstes();
        let _ = seq.starte_instanz(Stimme::Bass, id(41), 60, 127, NotenDauer::Gate);
        assert_eq!(seq.aktive_instanzstimmen(), 1, "Mono hat eine Hauptstimme");
        assert!(
            !seq.beende_instanz(id(40)),
            "alte Legato-ID liegt nur noch im Tail"
        );
        let nachher = seq.naechstes();
        assert!(
            (nachher - vorher).abs() < 1.0,
            "Legato-Uebergabe sprang unkontrolliert: {vorher} -> {nachher}"
        );
        assert!(seq.beende_instanz(id(41)));
    }

    #[test]
    fn glide_faehrt_hoerbar_und_rastet_exakt_am_ziel() {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_klang(Stimme::Bass, Klangart::Bass);
        seq.setze_spielweise(
            Stimme::Bass,
            StimmenModus::Glide {
                gleit_frames: 4_800,
            },
        );
        let start = id(42);
        let ziel = id(43);
        let _ = seq.starte_instanz(Stimme::Bass, start, 36, 127, NotenDauer::Gate);
        for _ in 0..2_000 {
            let _ = seq.naechstes();
        }
        let _ = seq.starte_instanz(Stimme::Bass, ziel, 48, 127, NotenDauer::Gate);
        assert!(
            !seq.beende_instanz(start),
            "alte Glide-ID darf Zielstimme nicht treffen"
        );
        let fahrt: Vec<f32> = (0..4_800).map(|_| seq.naechstes()).collect();

        let frequenz = |signal: &[f32]| -> f32 {
            let kreuzungen = signal
                .windows(2)
                .filter(|paar| paar[0] <= 0.0 && paar[1] > 0.0)
                .count();
            kreuzungen as f32 * FS / signal.len() as f32
        };
        let frueh = frequenz(&fahrt[700..2_000]);
        let spaet = frequenz(&fahrt[3_400..4_700]);
        assert!(
            spaet > frueh * 1.25,
            "Glide-Frequenz stieg nicht: frueh {frueh:.1} Hz, spaet {spaet:.1} Hz"
        );

        let stimme = seq.instanzstimmen.haupt[..seq.instanzstimmen.belegte_bis]
            .iter()
            .find(|stimme| stimme.id == Some(ziel))
            .expect("Zielstimme");
        assert_eq!(stimme.gleit_rest, 0);
        match stimme.quelle {
            Stimmenquelle::Klang(Klangzustand::Bass(bass)) => assert_eq!(bass.note(), 48),
            _ => panic!("Glide-Test braucht die Bass-Klangquelle"),
        }

        let zielsignal: Vec<f32> = (0..9_600).map(|_| seq.naechstes()).collect();
        let ziel_hz = frequenz(&zielsignal[2_000..9_000]);
        assert!(
            (ziel_hz - 130.81).abs() < 8.0,
            "Zielton ist nicht C3: {ziel_hz:.1} Hz"
        );
        assert!(seq.beende_instanz(ziel));
    }

    #[test]
    fn legacy_16_step_bleibt_ohne_instanz_bitgleich() {
        let mut a = Sequenzer::neu(FS);
        let mut b = Sequenzer::neu(FS);
        for seq in [&mut a, &mut b] {
            seq.setze_schritt(Stimme::Kick, 0, true);
            seq.setze_schritt(Stimme::HiHat, 4, true);
            seq.setze_schritt(Stimme::Bass, 8, true);
            seq.starte();
        }
        for frame in 0..24_000 {
            assert_eq!(
                a.naechstes().to_bits(),
                b.naechstes().to_bits(),
                "Legacy-Abweichung in Frame {frame}"
            );
        }
        assert_eq!(a.aktive_instanzstimmen(), 0);
        assert_eq!(b.aktive_instanzstimmen(), 0);
    }

    #[test]
    fn callbackpfad_alloziert_und_freigibt_nichts() {
        use crate::haufenzaehler;

        let mut seq = pad();
        // TLS und DSP einmal vor der Messung warm laufen lassen.
        let _ = seq.naechstes();
        haufenzaehler::nullen();
        for n in 0..MAX_POLY_STIMMEN + 4 {
            let _ = seq.starte_instanz(
                Stimme::Bass,
                id(2_000 + n as u32),
                48 + (n % 24) as u8,
                100,
                NotenDauer::Gate,
            );
            let _ = seq.naechstes();
        }
        let _ = seq.beende_alle_generation(7);
        for _ in 0..500 {
            let _ = seq.naechstes();
        }
        seq.saeubere();
        let allokationen = haufenzaehler::rufe();
        let bytes = haufenzaehler::gezaehlt();
        let freigaben = haufenzaehler::freigegeben();
        assert_eq!(
            allokationen, 0,
            "{allokationen} Heap-Anforderungen, {bytes} Byte"
        );
        assert_eq!(freigaben, 0, "{freigaben} Byte im Callbackpfad freigegeben");
        assert!(!core::mem::needs_drop::<PolyStimme>());
        assert!(core::mem::size_of::<PolyStimme>() < 1024);
    }

    /// Der Klaviaturpfad alloziert und gibt nichts frei.
    ///
    /// Vorbild ist `callbackpfad_alloziert_und_freigibt_nichts` eine
    /// Zeile darueber; gemessen wird hier der Weg, den ein Tastendruck
    /// wirklich nimmt: `spiele_taste` → `starte_instanz` → `starte`,
    /// `beende_taste` → `beende`, und `beende_alle_tasten` → dieser Pool.
    /// Mehr Tasten als Plaetze, damit auch das Stehlen mitlaeuft.
    #[test]
    fn klaviaturpfad_alloziert_und_freigibt_nichts() {
        use crate::haufenzaehler;

        let mut seq = pad();
        // TLS und DSP einmal vor der Messung warm laufen lassen.
        let _ = seq.naechstes();
        haufenzaehler::nullen();
        for n in 0..MAX_POLY_STIMMEN + 4 {
            seq.spiele_taste(Stimme::Bass, 36 + (n % 24) as u8, 1.0, n as u16);
            let _ = seq.naechstes();
        }
        for n in 0..8 {
            seq.beende_taste(Stimme::Bass, 36 + (n % 24) as u8, n as u16);
            let _ = seq.naechstes();
        }
        let _ = seq.beende_alle_tasten();
        for _ in 0..500 {
            let _ = seq.naechstes();
        }
        seq.saeubere();
        let allokationen = haufenzaehler::rufe();
        let bytes = haufenzaehler::gezaehlt();
        let freigaben = haufenzaehler::freigegeben();
        assert_eq!(
            allokationen, 0,
            "{allokationen} Heap-Anforderungen, {bytes} Byte"
        );
        assert_eq!(
            freigaben, 0,
            "{freigaben} Byte im Klaviaturpfad freigegeben"
        );
    }

    /// Ein Akkord auf der Klaviatur: drei Tasten, drei Haltungen.
    ///
    /// Gemessen wird die Haltung und nicht die Stimmenzahl.
    #[test]
    fn klaviatur_akkord_endet_taste_fuer_taste() {
        let mut seq = pad();
        let spur = Stimme::Bass.index();
        let c = NotenInstanzId::taste(spur, 48, 7);
        let e = NotenInstanzId::taste(spur, 52, 8);
        let g = NotenInstanzId::taste(spur, 55, 9);
        assert_eq!(haltung(&seq, c), None, "Vorbedingung: nichts klingt");

        seq.spiele_taste(Stimme::Bass, 48, 1.0, 7);
        seq.spiele_taste(Stimme::Bass, 52, 1.0, 8);
        seq.spiele_taste(Stimme::Bass, 55, 1.0, 9);
        for id in [c, e, g] {
            assert_eq!(haltung(&seq, id), Some(Haltung::Gehalten), "{id:?}");
        }

        // Die mittlere los: nur sie.
        seq.beende_taste(Stimme::Bass, 52, 8);
        assert_eq!(haltung(&seq, e), Some(Haltung::Losgelassen));
        assert_eq!(haltung(&seq, c), Some(Haltung::Gehalten));
        assert_eq!(haltung(&seq, g), Some(Haltung::Gehalten));

        // Eine fremde Nummer und eine fremde Tonhoehe treffen nichts.
        seq.beende_taste(Stimme::Bass, 48, 99);
        seq.beende_taste(Stimme::Bass, 60, 7);
        assert_eq!(haltung(&seq, c), Some(Haltung::Gehalten));
    }

    /// Zwei gleich hohe Anschlaege bleiben zwei.
    ///
    /// Der Schluessel traegt die Nummer des Tastendrucks; die Tonhoehe steht
    /// nur daneben. Deshalb verdraengt die zweite Taste die erste nicht.
    #[test]
    fn dieselbe_note_zweimal_von_der_klaviatur() {
        let mut seq = pad();
        let spur = Stimme::Bass.index();
        let erste = NotenInstanzId::taste(spur, 48, 100);
        let zweite = NotenInstanzId::taste(spur, 48, 101);
        seq.spiele_taste(Stimme::Bass, 48, 1.0, 100);
        seq.spiele_taste(Stimme::Bass, 48, 1.0, 101);
        assert_eq!(haltung(&seq, erste), Some(Haltung::Gehalten));
        assert_eq!(haltung(&seq, zweite), Some(Haltung::Gehalten));
        assert_eq!(seq.aktive_instanzstimmen(), 2);

        seq.beende_taste(Stimme::Bass, 48, 100);
        assert_eq!(haltung(&seq, erste), Some(Haltung::Losgelassen));
        assert_eq!(
            haltung(&seq, zweite),
            Some(Haltung::Gehalten),
            "die zweite gleiche Note ist mitgestorben"
        );
    }

    /// Der alte Draht bleibt einstimmig, und die Wege kreuzen sich nicht.
    ///
    /// Die Kontrolle zu den zwei Tests darueber: Ohne Nummer haengt der
    /// Schluessel nur an der Spur, die zweite Note uebernimmt die erste —
    /// und ein neues Note-Off mit Nummer erreicht sie nicht.
    #[test]
    fn klaviatur_ohne_nummer_bleibt_einstimmig() {
        let mut seq = pad();
        let spur = Stimme::Bass.index();
        let alt = NotenInstanzId::legacy(spur);
        seq.spiele_note(Stimme::Bass, 48, 1.0);
        assert_eq!(haltung(&seq, alt), Some(Haltung::Gehalten));
        seq.spiele_note(Stimme::Bass, 52, 1.0);
        assert_eq!(
            seq.aktive_instanzstimmen(),
            1,
            "ohne Nummer darf nur eine Stimme je Spur adressierbar sein"
        );

        // Ein Note-Off mit Nummer trifft den alten Schluessel nicht ...
        seq.beende_taste(Stimme::Bass, 52, 0);
        assert_eq!(haltung(&seq, alt), Some(Haltung::Gehalten));
        // ... und der alte sehr wohl.
        seq.beende_note(Stimme::Bass);
        assert_eq!(haltung(&seq, alt), Some(Haltung::Losgelassen));
    }

    /// Der Klaviaturschluessel stoesst nie mit einem Projektereignis zusammen.
    ///
    /// Die Kontrolle zu `beende_klaviatur`.
    #[test]
    fn alles_los_laesst_projektereignisse_stehen() {
        let mut seq = pad();
        let projekt = id(4_242);
        assert!(
            seq.starte_instanz(Stimme::Bass, projekt, 48, 100, NotenDauer::Gate)
                .is_some(),
            "Vorbedingung: das Projektereignis klingt"
        );
        seq.spiele_taste(Stimme::Bass, 52, 1.0, 1);
        seq.spiele_note(Stimme::Bass, 55, 1.0);
        let _ = seq.naechstes();
        assert_eq!(seq.aktive_instanzstimmen(), 3, "Vorbedingung");

        assert_eq!(
            seq.beende_alle_tasten(),
            2,
            "es haetten genau die zwei Tastenwege sein muessen"
        );
        assert_eq!(
            haltung(&seq, projekt),
            Some(Haltung::Gehalten),
            "das Projektereignis wurde mit losgelassen"
        );
    }

    #[test]
    fn instrumentlimit_stiehlt_nur_eigene_spur_und_altes_noteoff_trifft_nicht_neu() {
        let mut seq = pad();
        seq.setze_instanzquellvertrag(Stimme::Bass, 60, 1);
        let alt = id(81);
        let neu = id(82);
        let andere = id(83);
        assert!(
            seq.starte_instanz(Stimme::Kick, andere, 60, 100, NotenDauer::Gate)
                .is_some()
        );
        assert!(
            seq.starte_instanz(Stimme::Bass, alt, 60, 100, NotenDauer::Gate)
                .is_some()
        );
        assert!(
            seq.starte_instanz(Stimme::Bass, neu, 64, 100, NotenDauer::Gate)
                .is_some()
        );
        assert_eq!(
            seq.aktive_instanzstimmen(),
            2,
            "Limit begrenzt eine Spur, nicht den gesamten Pool"
        );
        assert!(
            !seq.beende_instanz(alt),
            "altes NoteOff darf Nachfolger nicht treffen"
        );
        assert!(
            seq.beende_instanz(andere),
            "andere Instrumentspur bleibt erhalten"
        );
        assert!(seq.beende_instanz(neu));
    }
}

/// Stereo-Samples live.
#[cfg(test)]
mod stereo_sample_tests {
    use super::*;
    use crate::decode::TrackPuffer;

    fn clip(kanaele: u16) -> Clip {
        let frames = 8192usize;
        let pcm: Vec<f32> = (0..frames * usize::from(kanaele))
            .map(|n| ((n * 29 % 101) as f32 - 50.0) / 128.0)
            .collect();
        let mut clip = Clip::default();
        let track = std::sync::Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            kanaele,
            48_000,
            frames,
        ));
        assert!(clip.setze(Some(track), 48_000.0).is_none());
        clip
    }

    fn schlage_an(pool: &mut Stimmenverwaltung, clips: &[Clip], schlag: u16) {
        for (spur, clip) in clips.iter().enumerate() {
            if schlag == 3 {
                pool.setze_modus(spur, StimmenModus::Glide { gleit_frames: 64 });
            }
            let note = 36 + schlag as u8;
            assert!(
                pool.starte(
                    spur,
                    NotenInstanzId::taste(spur, note, schlag + 1),
                    note,
                    100,
                    NotenDauer::Gate,
                    Klangzustand::Stumm,
                    clip,
                )
                .is_some()
            );
        }
    }

    /// Ein Stereo-Sample klingt live je Seite wie am Abgriff des Renders, Bit für Bit: im Hauptzweig, im Ausklang,
    /// beim Gleiten. Eine Monoquelle daneben liegt weiter auf beiden Seiten gleich. Der Callback allokiert nichts.
    #[test]
    fn ein_stereo_sample_klingt_live_wie_am_abgriff() {
        let clips = [clip(2), clip(1)];
        let mut live = Stimmenverwaltung::neu(48_000.0);
        let mut datei = Stimmenverwaltung::neu(48_000.0);
        let (mut verschieden, mut mono_klingt, mut ausklaenge) = (0.0f32, 0.0f32, 0usize);
        for n in 0..1500u32 {
            if n % 300 == 0 {
                schlage_an(&mut live, &clips, (n / 300) as u16);
                schlage_an(&mut datei, &clips, (n / 300) as u16);
            }
            let (mut l, mut r) = ([0.0f32; MAX_STIMMEN], [0.0f32; MAX_STIMMEN]);
            crate::haufenzaehler::nullen();
            live.naechste_summen_stereo(&clips, &mut l, &mut r);
            assert_eq!(
                (
                    crate::haufenzaehler::rufe(),
                    crate::haufenzaehler::freigegeben()
                ),
                (0, 0)
            );
            let mut seiten = [(0.0f32, 0.0f32); 2];
            let mut nimm = |_: NotenInstanzId, spur: usize, (a, b): (f32, f32)| {
                seiten[spur].0 += a;
                seiten[spur].1 += b;
                0.0
            };
            let abgriff: &mut StereoStimmenAbgriff<'_> = &mut nimm;
            let (mut weg, mut weg_r) = ([0.0f32; MAX_STIMMEN], [0.0f32; MAX_STIMMEN]);
            datei.naechste_summen_stereo_mit_gain(&clips, &mut weg, &mut weg_r, Some(abgriff));
            assert_eq!(
                (l[0].to_bits(), r[0].to_bits()),
                (seiten[0].0.to_bits(), seiten[0].1.to_bits()),
                "Frame {n}"
            );
            assert_eq!(
                l[1].to_bits(),
                r[1].to_bits(),
                "Mono liegt auf beiden Seiten"
            );
            verschieden = verschieden.max((l[0] - r[0]).abs());
            mono_klingt = mono_klingt.max(l[1].abs());
            ausklaenge = ausklaenge.max(live.aktive_ausklaenge());
        }
        assert!(verschieden > 0.05, "{verschieden}");
        assert!(mono_klingt > 0.05 && ausklaenge > 0);
    }

    /// Die Klaublende hält je Seite den letzten Wert, und ein Stereo-Sample zählt im Livebudget zwei Einheiten.
    #[test]
    fn eine_abgegebene_stereostimme_haelt_beide_seiten() {
        let clips = [clip(2), clip(1)];
        let mut pool = Stimmenverwaltung::neu(48_000.0);
        schlage_an(&mut pool, &clips, 0);
        let (mut l, mut r) = ([0.0f32; MAX_STIMMEN], [0.0f32; MAX_STIMMEN]);
        for _ in 0..40 {
            (l, r) = ([0.0; MAX_STIMMEN], [0.0; MAX_STIMMEN]);
            pool.naechste_summen_stereo(&clips, &mut l, &mut r);
        }
        assert_eq!(
            (pool.haupt[0].gewicht, pool.haupt[1].gewicht),
            (2, 1),
            "zwei Seiten sind zwei Faltungen"
        );
        assert_eq!(
            (pool.haupt[0].letzter_wert, pool.haupt[0].letzter_wert_r),
            (l[0], r[0])
        );
        assert_ne!(l[0].to_bits(), r[0].to_bits());
    }
}

#[cfg(test)]
mod zwei_stimmen_pool_tests {
    use super::*;
    use crate::decode::{SamplerBanken, SamplerQuelle, TrackPuffer};
    use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
    use crate::ressourcen::{
        Bedarf, Jobklasse, Quellschluessel, Ressourcenart, Ressourcenschluessel,
    };

    fn gleiche_stimme(a: &PolyStimme, b: &PolyStimme) {
        assert_eq!(
            (
                a.id,
                a.spur,
                a.note,
                a.kennung_generation,
                a.haltung,
                a.one_shot,
                a.start_reihenfolge
            ),
            (
                b.id,
                b.spur,
                b.note,
                b.kennung_generation,
                b.haltung,
                b.one_shot,
                b.start_reihenfolge
            )
        );
        assert_eq!(
            [
                a.letzter_betrag,
                a.ausblend_gain,
                a.ausblend_schritt,
                a.einblend_gain,
                a.einblend_schritt,
                a.gleit_faktor
            ]
            .map(f32::to_bits),
            [
                b.letzter_betrag,
                b.ausblend_gain,
                b.ausblend_schritt,
                b.einblend_gain,
                b.einblend_schritt,
                b.gleit_faktor
            ]
            .map(f32::to_bits)
        );
        assert_eq!(
            (a.gleit_rest, a.gleit_ziel, a.sample_grundnote, a.leitung),
            (b.gleit_rest, b.gleit_ziel, b.sample_grundnote, b.leitung)
        );
        match (&a.quelle, &b.quelle) {
            (Stimmenquelle::Sample(x), Stimmenquelle::Sample(y)) => {
                assert_eq!(x.zustandsbits(), y.zustandsbits())
            }
            (Stimmenquelle::Leer, Stimmenquelle::Leer) => {}
            _ => panic!("sample fixture changed source type"),
        }
    }

    #[tokio::test]
    async fn owned_zwei_stimmen_haupt_tail_glide_und_weiterlauf_bleiben_exakt() {
        let broker = Laufzeitbroker::speicherschonend();
        let key = |name: String| Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "owned-two-voice-test".into(),
                fingerprint: name,
                decoder_revision: 1,
            },
            art: Ressourcenart::SequenzerClip,
            verfahrens_revision: 540,
            parameter_digest: 0,
        };
        let banks = broker
            .anfordern(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: 20 * 1024 * 1024,
                    bytes_ergebnis_max: 18 * 1024 * 1024,
                    ergebnis: Some(key("bank".into())),
                    absicht: None,
                },
                |s| {
                    let q = SamplerBanken::bauen(&mut || s.soll_abbrechen())?;
                    let bytes = q.payload_bytes() as u64;
                    Ok::<_, String>(Erzeugt::neu(q, bytes))
                },
            )
            .await
            .unwrap();
        let (resident, peak) = SamplerQuelle::aufnahmegrenzen_max();
        let mut clips: Vec<Clip> = Vec::new();
        for (i, rate) in [44100, 48000, 96000, 48000, 44100, 96000, 48000, 96000]
            .into_iter()
            .enumerate()
        {
            let banks = banks.clone();
            let source = broker
                .anfordern(
                    Bedarf {
                        klasse: Jobklasse::Export,
                        cpu_einheiten: 1,
                        io_einheiten: 0,
                        bytes_spitze: peak + 4096 * 8,
                        bytes_ergebnis_max: resident,
                        ergebnis: Some(key(format!("source-{i}"))),
                        absicht: None,
                    },
                    move |s| {
                        // Mono: Nur Monoquellen teilen sich eine Paarfaltung.
                        let pcm: Vec<f32> = (0..4096)
                            .map(|n| ((n * 17 % 97) as f32 - 48.0) / 128.0)
                            .collect();
                        let raw = TrackPuffer::aus_samples(pcm.into_boxed_slice(), 1, rate, 4096);
                        let q = SamplerQuelle::bauen_fuer_rate(&raw, 48000, banks, &mut || {
                            s.soll_abbrechen()
                        })?;
                        let bytes = q.payload_bytes() as u64;
                        Ok::<_, String>(Erzeugt::neu(q, bytes))
                    },
                )
                .await
                .unwrap();
            let mut clip = Clip::default();
            assert!(
                clip.setze(Some(TrackPuffer::aus_sampler_leihe(source)), 48000.0)
                    .is_none()
            );
            clips.push(clip);
        }
        // Genuine right-Unity and different-width rejects must retain prepared unary values.
        // Returning None for everything fails the explicit Some assertions.
        for (right_factor, right_ready) in [(1.0, false), (1.5, true)] {
            let mut x = PolyStimme::leer(0);
            x.haltung = Haltung::Gehalten;
            x.quelle = Stimmenquelle::Sample(clips[0].neuer_abspieler(0.75, 1.0).unwrap());
            let mut y = PolyStimme::leer(1);
            y.spur = 1;
            y.haltung = Haltung::Gehalten;
            y.quelle = Stimmenquelle::Sample(clips[1].neuer_abspieler(0.5, right_factor).unwrap());
            x.quelle.loslassen(1.0 / 128.0);
            y.quelle.loslassen(1.0 / 128.0);
            let mut reference = [x, y];
            for _ in 0..64 {
                crate::haufenzaehler::nullen();
                let (a, b, paired) = Stimmenverwaltung::sample_paar(&clips, &mut x, &mut y);
                let heap = (
                    crate::haufenzaehler::rufe(),
                    crate::haufenzaehler::freigegeben(),
                );
                assert_eq!(heap, (0, 0));
                assert!(a.is_some(), "prepared left window lost on reject");
                assert_eq!(b.is_some(), right_ready, "independent right eligibility");
                assert!(
                    !paired,
                    "fixture requires Unity or genuinely unequal bank widths"
                );
                for (i, (stimme, roh)) in [(&mut x, a), (&mut y, b)].into_iter().enumerate() {
                    let Stimmenquelle::Sample(cursor) = &mut stimme.quelle else {
                        panic!("sample")
                    };
                    let Stimmenquelle::Sample(expected) = &mut reference[i].quelle else {
                        panic!("sample")
                    };
                    let value = if let Some(roh) = roh {
                        clips[i].naechstes_fuer_mit_roh(cursor, roh)
                    } else {
                        clips[i].naechstes_fuer(cursor)
                    };
                    let old = clips[i].naechstes_fuer(expected);
                    assert_eq!(value.to_bits(), old.to_bits());
                    assert_eq!(
                        stimme.nach_sample(value).to_bits(),
                        reference[i].nach_sample(old).to_bits()
                    );
                    gleiche_stimme(stimme, &reference[i]);
                }
            }
        }
        let mut actual = Stimmenverwaltung::neu(48000.0);
        let mut unary = Stimmenverwaltung::neu(48000.0);
        for n in 0..2048 {
            if n < 512 && n % 128 == 0 {
                for i in 0..32 {
                    let id =
                        NotenInstanzId::taste(i % 8, [24, 36, 48, 60][i / 8], (i / 8 + 1) as u16);
                    for pool in [&mut actual, &mut unary] {
                        assert!(
                            pool.starte(
                                i % 8,
                                id,
                                [24, 36, 48, 60][i / 8],
                                96,
                                super::super::NotenDauer::OneShot,
                                Klangzustand::Stumm,
                                &clips[i % 8]
                            )
                            .is_some()
                        );
                    }
                }
            }
            if n == 512 {
                for pool in [&mut actual, &mut unary] {
                    pool.setze_modus(0, StimmenModus::Glide { gleit_frames: 33 });
                    assert!(
                        pool.starte(
                            0,
                            NotenInstanzId::taste(0, 48, 9),
                            48,
                            96,
                            super::super::NotenDauer::OneShot,
                            Klangzustand::Stumm,
                            &clips[0]
                        )
                        .is_some()
                    );
                }
            }
            if n % 128 == 0 {
                actual.saeubere();
                unary.saeubere();
            }
            let mut a = [0.0f32; MAX_STIMMEN];
            let mut b = a;
            crate::haufenzaehler::nullen();
            actual.naechste_summen_mit_gain(&clips, &mut a, None);
            let heap = (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben(),
            );
            unary.naechste_summen_mit_gain_einzelreferenz(&clips, &mut b, None);
            assert_eq!(heap, (0, 0));
            assert_eq!(a.map(f32::to_bits), b.map(f32::to_bits), "frame {n}");
            assert_eq!(
                actual.owned_sample_rufe, unary.owned_sample_rufe,
                "actual main/tail and audible counts"
            );
            assert_eq!(
                (actual.belegte_bis, actual.ausklang_bis),
                (unary.belegte_bis, unary.ausklang_bis)
            );
            for (a, b) in actual
                .haupt
                .iter()
                .zip(unary.haupt.iter())
                .chain(actual.ausklang.iter().zip(unary.ausklang.iter()))
            {
                gleiche_stimme(a, b);
            }
        }
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("avx") {
            assert!(
                actual.owned_sample_paare[0] > 0,
                "main pair path never executed"
            );
            assert!(
                actual.owned_sample_paare[1] > 0,
                "tail pair path never executed"
            );
        }
        assert_eq!(unary.owned_sample_paare, [0, 0]);
        drop(actual);
        drop(unary);
        drop(clips);
        drop(banks);
        for _ in 0..3 {
            broker.haushalt().cache().unbenutzte_entfernen();
        }
        assert_eq!(broker.cachebilanz().bytes, 0);
    }

    /// Die Spurmaske, die der Renderdurchlauf zurückgibt, ist Frame für Frame die, die `aktive_spurmaske` vor dem
    /// Rendern rechnet — auch während Stimmen ausklingen und frei werden. Eine Stimme mit einer Spur jenseits der
    /// Wortbreite panikt in keiner der beiden und setzt kein Bit.
    #[test]
    fn spurmaske_aus_dem_renderdurchlauf_ist_die_vorher_gerechnete() {
        const FS: f32 = 48_000.0;
        let id = |event: u32| NotenInstanzId {
            generation: 7,
            container: 11,
            event,
            occurrence: 0,
            loop_iteration: 0,
            sub_index: 0,
            reserved: 0,
        };
        let clips: Vec<Clip> = (0..MAX_STIMMEN).map(|_| Clip::default()).collect();
        let mut pool = Stimmenverwaltung::neu(FS);
        let kick = Klangzustand::neu(crate::audio::sequenzer::Klangart::Kick, FS);
        for (k, spur) in [0usize, 31, 63, 5, 5].into_iter().enumerate() {
            assert!(
                pool.starte(
                    spur,
                    id(k as u32),
                    60,
                    100,
                    NotenDauer::OneShot,
                    kick,
                    &clips[spur]
                )
                .is_some(),
                "Instanz auf Spur {spur}"
            );
        }
        let mut gesehen = 0u64;
        for frame in 0..96_000 {
            let vorher = pool.aktive_spurmaske();
            let mut summen = [0.0f32; MAX_STIMMEN];
            let maske = pool.naechste_summen(&clips, &mut summen);
            assert_eq!(maske, vorher, "Frame {frame}");
            gesehen |= maske;
        }
        assert_eq!(
            gesehen,
            1 | (1 << 5) | (1 << 31) | (1 << 63),
            "Kontrolle: alle vier Spuren klangen"
        );
        assert!(pool.ruht(), "die Kicks klingen in zwei Sekunden aus");
        assert_eq!(pool.naechste_summen(&clips, &mut [0.0; MAX_STIMMEN]), 0);
        // Eine Spur jenseits der Wortbreite, von Hand gesetzt — `starte` lässt sie nicht zu.
        assert!(
            pool.starte(2, id(99), 60, 100, NotenDauer::OneShot, kick, &clips[2])
                .is_some()
        );
        let platz = pool.haupt[..pool.belegte_bis]
            .iter()
            .position(PolyStimme::belegt)
            .expect("die Instanz ist belegt");
        pool.haupt[platz].spur = 70;
        assert_eq!(pool.aktive_spurmaske(), 0, "Spur 70 setzt kein Bit");
        assert_eq!(pool.naechste_summen(&clips, &mut [0.0; MAX_STIMMEN]), 0);
    }

    /// `vorab_beruehren` schreibt genau den Anfang jeder Leitung (`vorab_laenge` Werte, +0,0) und sonst nichts. Nach
    /// `Stimmenverwaltung::neu` steht dort Bit für Bit +0,0 wie in der Nullallokation: Am Klang ändert sich nichts.
    /// Die Länge deckt bei 44,1/48/96 kHz die Anregung eines Pluck bis MIDI 24 (`Fs/f`).
    #[test]
    fn leitungsanfang_wird_vorab_beschrieben_und_bleibt_null() {
        for (fs, soll) in [
            (44_100.0f32, 13_312),
            (48_000.0, 15_360),
            (96_000.0, 15_360),
        ] {
            let laenge = vorab_laenge(fs);
            let noetig = fs / crate::audio::sequenzer::instrumente::frequenz(PLUCK_VORAB_NOTE);
            let raum = crate::audio::sequenzer::geraete::thanatos_leitung_bedarf(fs);
            assert_eq!(laenge, soll, "{fs} Hz");
            assert!(
                laenge as f32 >= noetig && laenge >= LEITUNG_VORAB && laenge >= raum,
                "{fs} Hz: {laenge} < {noetig} oder < {raum}"
            );
            assert!(
                laenge.is_multiple_of(SEITE_WERTE) && laenge < PLUCK_LEITUNG,
                "{fs} Hz: {laenge}"
            );
            assert!(
                (noetig.ceil() as usize).div_ceil(SEITE_WERTE) * SEITE_WERTE < raum,
                "Kontrolle {fs} Hz: die Pluck-Länge deckt den Raum schon"
            );
        }
        let vorab = vorab_laenge(48_000.0);
        let mut flaeche = vec![f32::NAN; 3 * PLUCK_LEITUNG];
        vorab_beruehren(&mut flaeche, vorab);
        for (i, leitung) in flaeche.chunks(PLUCK_LEITUNG).enumerate() {
            let (anfang, rest) = leitung.split_at(vorab);
            assert!(
                anfang.iter().all(|w| w.to_bits() == 0),
                "Leitung {i}: Anfang nicht beschrieben"
            );
            assert!(
                rest.iter().all(|w| w.is_nan()),
                "Leitung {i}: hinter dem Anfang beschrieben"
            );
        }
        let pool = Stimmenverwaltung::neu(48_000.0);
        let zahl = MAX_POLY_STIMMEN + MAX_AUSKLANG_STIMMEN;
        assert_eq!(pool.leitungen.len(), zahl * PLUCK_LEITUNG);
        for i in 0..zahl {
            let anfang = &pool.leitungen[i * PLUCK_LEITUNG..i * PLUCK_LEITUNG + vorab];
            assert!(
                anfang.iter().all(|w| w.to_bits() == 0),
                "Leitung {i}: der vorab beschriebene Anfang ist nicht +0,0"
            );
        }
    }

    /// An den Speicherseiten selbst: Nach `Stimmenverwaltung::neu` liegen die Seiten des ersten und des letzten vorab
    /// beschriebenen Werts jeder Leitung im Arbeitssatz des Prozesses (sie sind angelegt, der Drive löst im Callback
    /// keinen Seitenfehler aus). Kontrolle: Eine Seite hinter dem Anfang ist nicht angelegt (sonst misst die Abfrage
    /// nichts). Gefragt werden nur Seiten des eigenen Pools, darum stören parallele Tests nicht.
    #[cfg(windows)]
    #[test]
    fn leitungsanfang_ist_nach_dem_bau_angelegt() {
        #[repr(C)]
        struct Eintrag {
            adresse: *mut core::ffi::c_void,
            merkmale: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn K32QueryWorkingSetEx(
                prozess: *mut core::ffi::c_void,
                eintraege: *mut Eintrag,
                groesse: u32,
            ) -> i32;
        }
        let mut pool = Stimmenverwaltung::neu(44_100.0);
        let zahl = MAX_POLY_STIMMEN + MAX_AUSKLANG_STIMMEN;
        let vorab = vorab_laenge(44_100.0);
        let hinten = vorab + SEITE_WERTE + SEITE_WERTE / 2;
        assert!(
            vorab > SEITE_WERTE && hinten + SEITE_WERTE < PLUCK_LEITUNG,
            "vorab {vorab}"
        );
        let basis = pool.leitungen.as_mut_ptr();
        let mut abfrage: Vec<Eintrag> = (0..zahl)
            .flat_map(|i| {
                [0, vorab - 1, hinten].map(|k| Eintrag {
                    adresse: basis
                        .wrapping_add(i * PLUCK_LEITUNG + k)
                        .cast::<core::ffi::c_void>(),
                    merkmale: 0,
                })
            })
            .collect();
        let groesse = (abfrage.len() * size_of::<Eintrag>()) as u32;
        // SAFETY: Pseudohandle des eigenen Prozesses und ein Zeiger auf lebende Einträge in der angegebenen Grösse;
        // die Adressen liegen im lebenden Pool und werden nur abgefragt, nicht gelesen.
        let ok =
            unsafe { K32QueryWorkingSetEx(GetCurrentProcess(), abfrage.as_mut_ptr(), groesse) };
        assert_ne!(ok, 0, "K32QueryWorkingSetEx scheiterte");
        let angelegt = |e: &Eintrag| e.merkmale & 1 == 1;
        for (i, drei) in abfrage.chunks(3).enumerate() {
            assert!(
                angelegt(&drei[0]) && angelegt(&drei[1]),
                "Leitung {i}: Anfang bei {:?} nicht angelegt",
                drei[0].adresse
            );
            assert!(
                !angelegt(&drei[2]),
                "Kontrolle Leitung {i}: die Seite hinter dem Anfang bei {:?} ist angelegt",
                drei[2].adresse
            );
        }
        drop(pool);
    }

    /// Charons Drive über einen Leitungstausch im Pool. Ein doppeltes Note-On derselben Kennung schickt die klingende
    /// Instanz in die Ausklangbank; ihre Leitung mit den Verläufen des Drive wandert mit, der Hauptplatz bekommt die
    /// freie Leitung des Ausklangplatzes, und die neue Instanz beginnt dort frisch. Beide klingen endlich, und der
    /// Ausklang springt nicht: Die grösste Stufe der Spur nach dem Tausch liegt im Mass der Stufen davor.
    #[test]
    fn drive_ueber_einen_leitungstausch_im_pool() {
        use crate::audio::sequenzer::geraete::{GeraeteStimme, vorgaben};
        const FS: f32 = 48_000.0;
        const SPUR: usize = 3;
        let id = NotenInstanzId {
            generation: 7,
            container: 11,
            event: 1,
            occurrence: 0,
            loop_iteration: 0,
            sub_index: 0,
            reserved: 0,
        };
        let clips: Vec<Clip> = (0..MAX_STIMMEN).map(|_| Clip::default()).collect();
        let mut werte = vorgaben(GeraeteStimme::AcidLadder);
        werte[9] = 24.0;
        werte[10] = 2.0;
        let vorlage = GeraeteZustand::neu(GeraeteStimme::AcidLadder, FS);
        let tausch = 4_800usize;
        let lauf = |leeren: bool| -> (Vec<f32>, u8, u8) {
            let mut pool = Stimmenverwaltung::neu(FS);
            let start = |pool: &mut Stimmenverwaltung, note: u8| {
                pool.starte_geraet(
                    SPUR,
                    id,
                    note,
                    127,
                    NotenDauer::Gate,
                    vorlage,
                    &werte,
                    1,
                    Metallquelle::OHNE,
                )
                .is_some()
            };
            let erste = |pool: &Stimmenverwaltung| {
                pool.haupt[..pool.belegte_bis]
                    .iter()
                    .find(|s| s.belegt())
                    .map(|s| s.leitung)
            };
            assert!(start(&mut pool, 41), "der erste Ton");
            let (mut alt, mut neu) = (0u8, 0u8);
            let mut aus = Vec::with_capacity(9_600);
            for n in 0..9_600 {
                if n == tausch {
                    alt = erste(&pool).expect("der erste Ton klingt");
                    assert!(start(&mut pool, 44), "der zweite Ton");
                    neu = erste(&pool).expect("der zweite Ton klingt");
                    assert!(
                        pool.ausklang[..pool.ausklang_bis]
                            .iter()
                            .any(|s| s.belegt() && s.leitung == alt),
                        "die Leitung wandert nicht mit in den Ausklang"
                    );
                    if leeren {
                        let von = usize::from(alt) * PLUCK_LEITUNG;
                        pool.leitungen[von..von + LEITUNG_VORAB].fill(0.0);
                    }
                }
                let mut summen = [0.0f32; MAX_STIMMEN];
                let _ = pool.naechste_summen(&clips, &mut summen);
                aus.push(summen[SPUR]);
            }
            (aus, alt, neu)
        };
        let (aus, alt, neu) = lauf(false);
        let (geleert, _, _) = lauf(true);
        let stufe = |von: usize, bis: usize| {
            aus[von..bis]
                .windows(2)
                .map(|w| (w[1] - w[0]).abs())
                .fold(0.0f32, f32::max)
        };
        let (vorher, nachher) = (stufe(tausch - 2_400, tausch), stufe(tausch, tausch + 480));
        let abstand = aus
            .iter()
            .zip(&geleert)
            .skip(tausch)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        println!(
            "Leitungstausch: Leitung {alt} in den Ausklang, {neu} neu; Stufe vorher {vorher:.4}, nachher \
             {nachher:.4}; Abstand zur geleerten Leitung {abstand:.4}"
        );
        assert_ne!(alt, neu, "kein Tausch");
        assert!(
            aus.iter().all(|x| x.is_finite() && !x.is_subnormal()),
            "nicht endlich oder subnormal"
        );
        assert!(
            aus[..tausch].iter().any(|x| x.abs() > 1e-2),
            "der erste Ton ist still"
        );
        assert!(
            nachher <= 2.0 * vorher + 1e-3,
            "der Ausklang springt: {nachher} gegen {vorher}"
        );
        assert!(
            abstand > 1e-2,
            "Kontrolle: die Leitung zählt nicht ({abstand})"
        );
    }

    /// Arbeitssatz und private Bytes dieses Prozesses in Byte
    /// (`PROCESS_MEMORY_COUNTERS_EX` aus psapi.h, `K32GetProcessMemoryInfo` aus
    /// kernel32). Nur fuer die Messung; kein Produktcode.
    #[cfg(windows)]
    fn prozessspeicher() -> (usize, usize) {
        #[repr(C)]
        #[derive(Default)]
        struct Zaehler {
            cb: u32,
            page_fault_count: u32,
            peak_working_set_size: usize,
            working_set_size: usize,
            quota_peak_paged_pool_usage: usize,
            quota_paged_pool_usage: usize,
            quota_peak_non_paged_pool_usage: usize,
            quota_non_paged_pool_usage: usize,
            pagefile_usage: usize,
            peak_pagefile_usage: usize,
            private_usage: usize,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn K32GetProcessMemoryInfo(
                prozess: *mut core::ffi::c_void,
                zaehler: *mut Zaehler,
                groesse: u32,
            ) -> i32;
        }
        let mut z = Zaehler {
            cb: size_of::<Zaehler>() as u32,
            ..Zaehler::default()
        };
        // SAFETY: Pseudohandle des eigenen Prozesses und ein Zeiger auf eine
        // lebende, richtig grosse Struktur mit gesetztem `cb`.
        let ok = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut z, z.cb) };
        assert_ne!(ok, 0, "K32GetProcessMemoryInfo scheiterte");
        (z.working_set_size, z.private_usage)
    }

    /// 17 Sequenzer (global plus sechzehn Decks) bauen je einen Pool mit 128 Pluck-Leitungen zu
    /// 64 KiB. Gemessen wird, was das am Arbeitssatz des Prozesses kostet - einmal mit der
    /// Bauform des Pools, einmal (Kontrolle) mit `vec![[0.0f32; N]; 128]`, das jede Leitung
    /// kopiert und damit jede Seite beruehrt. Die Schranke folgt darum der Vorab-Länge.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn pool_belegt_keinen_arbeitsspeicher() {
        const SEQUENZER: usize = 17;
        const MIB: f64 = 1024.0 * 1024.0;
        let leitungen_je_pool = MAX_POLY_STIMMEN + MAX_AUSKLANG_STIMMEN;
        let soll_mib = (SEQUENZER * leitungen_je_pool * PLUCK_LEITUNG * 4) as f64 / MIB;

        // Kontrolle zuerst: die kopierende Bauform muss den Arbeitssatz sichtbar heben,
        // sonst misst dieser Test nichts.
        let (ws0, pv0) = prozessspeicher();
        let alt: Vec<Box<[Leitung]>> = (0..SEQUENZER)
            .map(|_| vec![[0.0f32; PLUCK_LEITUNG]; leitungen_je_pool].into_boxed_slice())
            .collect();
        let (ws1, pv1) = prozessspeicher();
        assert_eq!(alt.len(), SEQUENZER);
        drop(alt);

        let (ws2, pv2) = prozessspeicher();
        let neu: Vec<Stimmenverwaltung> = (0..SEQUENZER)
            .map(|_| Stimmenverwaltung::neu(48_000.0))
            .collect();
        let (ws3, pv3) = prozessspeicher();
        assert_eq!(neu.len(), SEQUENZER);

        let alt_ws = (ws1.saturating_sub(ws0)) as f64 / MIB;
        let alt_pv = (pv1.saturating_sub(pv0)) as f64 / MIB;
        let neu_ws = (ws3.saturating_sub(ws2)) as f64 / MIB;
        let neu_pv = (pv3.saturating_sub(pv2)) as f64 / MIB;
        println!(
            "{SEQUENZER} Pools, Leitungen zusammen {soll_mib:.1} MiB | Vergleichsform: Arbeitssatz +{alt_ws:.1} MiB, privat +{alt_pv:.1} MiB | Pool: Arbeitssatz +{neu_ws:.1} MiB, privat +{neu_pv:.1} MiB"
        );
        assert!(
            alt_ws > soll_mib * 0.9,
            "Kontrolle: die Vergleichsform hob den Arbeitssatz nur um {alt_ws:.1} MiB"
        );
        let anteil = vorab_laenge(48_000.0) as f64 / PLUCK_LEITUNG as f64;
        assert!(
            neu_ws < soll_mib * (anteil + 0.03),
            "der Pool belegt {neu_ws:.1} MiB Arbeitssatz, mehr als seinen vorab beschriebenen Anfang"
        );
        drop(neu);
    }
}
