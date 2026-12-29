//! Der Step-Sequenzer.
//!
//! Echtzeit-Zone.
//!
//! Eine einzige Uhr, und die läuft im Callback. Kein eigener Thread, kein
//! Timer. Ein Thread mit `sleep` erzeugt Jitter im Millisekundenbereich und
//! bräuchte Locks auf den Audio-Zustand — beides verboten.

mod ausschnitt;
#[cfg(test)]
mod bitgleich_tests;
mod clip;
#[cfg(test)]
mod clip_tonhoehe_tests;
mod fm;
/// Die Hades-Beatgeräte: Katalog, Befehlssätze, Gerätestimmen.
#[allow(dead_code)]
pub mod geraete;
/// Ein Clip auf die Rate des Geräts — Steuerpfad, nicht Echtzeit.
mod geraeterate;
mod instrumente;
mod kanalzug;
mod klang;
/// Live-Werte der Geräteregler gleiten über den Abstand der Werte.
mod live_rampe;
mod livebudget;
// Der Mix des Sequenzers: Ducker, Raum, Delay, Return-Hochpass, Summenkette.
/// Stetige Reglerfahrten der Gerätestimmen aus Musterbahnen.
mod fahrten;
/// Dieselben Fahrten auf Effektregler der Spuren.
mod fx_fahrten;
pub(crate) use fx_fahrten::{FxFahrten, FxStrecke, FxZiel};
mod mix;
#[cfg(test)]
mod mix_tests;
/// Die gezupfte Saite und ihre Verzoegerungsleitung.
mod pluck;
mod polyphonie;
/// Die benannte Klangpalette ueber den gebauten Instrumenten.
///
/// Ein oeffentlicher Unterordner und keine Einzelexporte: Die Namen
/// darin (`von_id`, `pegel_db`, `Gruppe`) sind erst mit ihrem Modul
/// eindeutig — `presets::von_id` sagt, wovon die Rede ist, ein nacktes
/// `von_id` neben `Klangart::von_name` nicht.
pub mod presets;
/// Die Ruhe ausgeschalteter Bahnen, bahngenau.
mod ruhe;
#[cfg(test)]
mod seq64_tests;
mod stapel;
#[cfg(test)]
mod stereo_tests;
mod stereobild;
mod stimmen;
/// Ein Send je Stimme in ein Effektpaar.
mod stimmenfx;
mod synth;
/// Breite für Klänge, die auf beiden Seiten dasselbe spielen.
mod weite;

use super::dsp::{Band, Filterart, Glaetter, db_zu_linear};
pub use ausschnitt::SampleAusschnitt;
pub use clip::Clip;
pub use clip::{CLIP_TONHOEHE_MAX, clip_tonfaktor};
pub use geraete::Innen;
pub use geraeterate::clip_fuer_geraet;
use kanalzug::StimmenZug;
pub use klang::{KLANG_PARAM_ZAHL, KlangParam, Klangart, Klangzustand};
pub use mix::RUECKWEGE as MIX_RUECKWEGE;
use mix::{Filterweg, Mix, MixBaustein};
pub use mix::{
    MESSWEGE, Messplatz, MixBefehl, MixKennung, MixReturn, MixSpurwert, SUMME_PRESETS, ZUG_MAX_DB,
    ZUG_MIN_DB, kennung_aufloesen as mix_kennung_aufloesen, summe_vorgaben as mix_summe_vorgaben,
};
pub(crate) use mix::{clubfahrt_bereich, clubfahrt_platz};
use pluck::{Leitung, PLUCK_LEITUNG};
use polyphonie::StereoStimmenAbgriff;
use polyphonie::Stimmenverwaltung;
pub use polyphonie::{MAX_POLY_STIMMEN, NotenDauer, NotenInstanzId, StimmenModus, Stimmenkennung};
pub use ruhe::Herkunft;
pub use stereobild::BREITE_MAX;
use stereobild::Stereobild;
use stimmenfx::StimmenFx;
pub use synth::{MAX_NOTE, MIN_NOTE};

#[cfg(test)]
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct OwnedInstanzprobe {
    pub(crate) haupt: u64,
    pub(crate) ausklang: u64,
    pub(crate) hoerbar_haupt: u64,
    pub(crate) hoerbar_ausklang: u64,
    pub(crate) gleitend: u64,
    pub(crate) sample_rufe_haupt: u64,
    pub(crate) sample_rufe_ausklang: u64,
    pub(crate) hoerbare_rufe_haupt: u64,
    pub(crate) hoerbare_rufe_ausklang: u64,
}

/// Sechzehn Sechzehntel sind ein Takt.
pub const SCHRITTE: usize = 16;

/// Wie viele Stimmen gebaut sind: Kick, Snare, HiHat, Bass.
///
/// Diese vier sind festverdrahtete Strukturen und haben Namen, die auf der Leitung
/// stehen. Die Zahl bleibt bei 4 — sie ist die Länge von [`Stimme::alle`] und der
/// Bezugsrahmen von [`Sequenzer::belegung`].
pub const STIMMEN: usize = 4;

/// Höchstens 64 Instrumentenspuren. Speicher entsteht im Steuerpfad und kommt über
/// rtrb. Die Mischschleife besucht nur laufende und ausklingende Stimmen, nicht die
/// Speicherdecke.
pub const MAX_STIMMEN: usize = 64;

/// Wie lang jede Liste je Spur auf der Leitung und in den Dateien mindestens
/// ist: sechzehn.
///
/// Gelesen wird jede Länge von 1 bis [`MAX_STIMMEN`]; was fehlt, ist seine Vorgabe.
/// Die Zahl ist darum eine Formatzusage, kein Speicher und keine
/// Schleifengrenze — im Callback kommt sie nicht vor.
pub const ALT_SPURBREITE: usize = 16;

/// So viele Spuren hat ein frischer Sequenzer. Mehr kosten eine Allokation im
/// Steuer-Pfad und einen Tausch über den Ringbuffer.
pub const STARTSPUREN: usize = 8;

/// Vier.
pub const VORGABE_STIMMEN: usize = 4;

/// Die Vorgabe muss in die Obergrenze passen, und die vier gebauten Stimmen
/// müssen hineinpassen — geprüft beim Übersetzen, wie beim Deck.
const _: () = assert!(
    VORGABE_STIMMEN >= 1 && VORGABE_STIMMEN <= STARTSPUREN && STIMMEN <= STARTSPUREN,
    "VORGABE_STIMMEN und die vier gebauten Stimmen muessen in STARTSPUREN passen"
);

/// Ein Bit je Stimme, ohne Schieben über die Wortbreite.
const _: () = assert!(MAX_STIMMEN <= 64 && STARTSPUREN <= MAX_STIMMEN);

/// Die Altbreite liegt zwischen dem, was ein frischer Sequenzer anlegt, und der
/// Decke.
const _: () = assert!(
    STARTSPUREN <= ALT_SPURBREITE && ALT_SPURBREITE <= MAX_STIMMEN,
    "ALT_SPURBREITE muss zwischen STARTSPUREN und MAX_STIMMEN liegen"
);

/// Acht Plätze, nicht beliebig viele: Der Sequenzer hält sie als feste
/// Copy-Struktur im Callback, ohne Heap und ohne Zeiger. Acht Muster à 16
/// Schritte à 4 Stimmen sind 512 Wahrheitswerte — das kostet nichts und reicht für
/// Intro, Break, Drop, Outro und Varianten.
pub const SLOTS: usize = 8;

/// Der feste Grundpegel der Stimmensumme (rund -1,94 dB), live und im Render. Eine eingefrorene Fassung nimmt ihn
/// heraus, weil sie ihn beim Abspielen noch einmal durchläuft (`projekt::seq_freeze`).
pub const SEQ_GRUNDPEGEL: f32 = 0.8;

/// Ein Glied ist „Muster X, N mal". Sechzehn Glieder mit je bis zu 64
/// Wiederholungen sind über tausend Takte — mehr als ein Stück braucht.
pub const KETTE_MAX: usize = 16;

/// Die Anschlagstärke, mit der ein frischer Schritt anfängt.
///
/// Nicht 127: Wer lauter will, soll nach oben ziehen können. Ein Muster, das
/// am Anschlag beginnt, kennt nur eine Richtung.
pub const VELOCITY_VORGABE: u8 = 100;

/// Vier, nicht beliebig viele: Bei 220 BPM ist ein Sechzehntel 68 ms lang,
/// vier Auslöser darin sitzen 17 ms auseinander. Mehr wäre kein Roll mehr,
/// sondern ein Ton — und die Zahl deckelt zugleich die Schleife im Callback.
pub const RATCHET_MAX: u8 = 4;

pub const RATCHET_VORGABE: u8 = 1;

/// 0 heisst „keine Gruppe".
pub const CHOKE_GRUPPEN: u8 = 4;

/// Wie lange die Choke-Rampe braucht, in Millisekunden.
///
/// Linear auf exakt null, nicht exponentiell wie [`TAU_STIMME_MS`]: Eine e-Funktion
/// erreicht die Null nie, und ein Clip, der nie ruht, hielte den Sequenzer wach.
/// Acht Millisekunden sind bei 48 kHz 384 Frames — lang genug gegen den Klick und
/// kurz genug, dass die geschlossene HiHat die offene wirklich abschneidet.
const CHOKE_MS: f32 = 8.0;
/// Ab dieser Länge ist eine Aufnahme kein Trommelschlag mehr und setzt auch mitten im Stück ein.
const EINSTIEG_AUFNAHME_S: f64 = 1.0;
/// So viel der Aufnahme muss an der Einstiegsstelle noch übrig sein.
const EINSTIEG_REST_S: f64 = 0.1;

// Ein Zaehler und keine Zeitmessung: Eine Zeit haengt an der Maschine, die Zahl
// der gerechneten Stimmen an der Rechnung. Ob die ruhenden uebersprungen werden,
// ist zaehlbar.
#[cfg(test)]
thread_local! {
    pub(crate) static STIMM_RUFE: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    /// Thread-lokal aus demselben Grund wie `STIMM_RUFE`.
    pub(crate) static OHNE_UEBERSPRINGEN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static FOLGE_NICHT_IN_DER_RUHE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// Die Referenz, gegen die `stereo_tests` den Stereoweg Bit für Bit hält; dieselbe Bauart wie
    /// `naechste_summen_mit_gain_einzelreferenz` im Pool.
    pub(crate) static MONOWEG_VON_VORHER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    pub(crate) static KLANG_GLEITET_IMMER: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Gleitet der Pegel aus dem Satz eines Musters immer (nur die Kontrolle der Tests)? Im Release ist es eine Konstante.
#[cfg(test)]
pub(crate) fn klang_gleitet_immer() -> bool {
    KLANG_GLEITET_IMMER.with(std::cell::Cell::get)
}

#[cfg(not(test))]
#[inline(always)]
pub(crate) fn klang_gleitet_immer() -> bool {
    false
}

/// Setzt den Zaehler dieses Threads zurueck.
#[cfg(test)]
fn stimm_rufe_nullen() {
    STIMM_RUFE.with(|c| c.set(0));
}

#[cfg(test)]
fn stimm_rufe() -> u64 {
    STIMM_RUFE.with(|c| c.get())
}

/// Welche Stimme gemeint ist.
///
/// Die vier gebauten haben Namen; alles darüber ist eine freie Stimme und trägt
/// nur ihre Nummer. Eine freie Stimme ist ein Sample-Platz: Sie löst ihren Clip aus
/// und schweigt ohne.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stimme {
    Kick,
    Snare,
    HiHat,
    /// Die melodische Stimme: Sägezahn, Tiefpass, ADSR.
    Bass,
    /// Eine freie Stimme, `0` ist die fünfte. Nur Sample, kein gebauter Klang.
    Frei(u8),
}

impl Stimme {
    #[inline]
    pub fn index(self) -> usize {
        match self {
            Stimme::Kick => 0,
            Stimme::Snare => 1,
            Stimme::HiHat => 2,
            Stimme::Bass => 3,
            // Geklemmt statt gepanikt: Ein Index ausserhalb darf im Callback nicht stürzen,
            // und der Steuer-Pfad prüft ohnehin schon.
            Stimme::Frei(n) => (STIMMEN + n as usize).min(MAX_STIMMEN - 1),
        }
    }

    /// Die ersten `anzahl` Stimmen in fester Reihenfolge — dieselbe wie im
    /// Muster.
    ///
    /// `alle_bis(STIMMEN)` sind die vier gebauten, `alle_bis(MAX_STIMMEN)` sind alle.
    ///
    /// Callback-fest: ein Bereich und eine Abbildung, keine Allokation.
    pub fn alle_bis(anzahl: usize) -> impl Iterator<Item = Stimme> {
        (0..anzahl.min(MAX_STIMMEN)).map(Stimme::von_index)
    }

    /// Die Stimme zu einem Index, geklemmt auf `0..MAX_STIMMEN`.
    ///
    /// Der Umkehrweg zu [`Stimme::index`], und die einzige Stelle, an der aus
    /// einer Zahl eine Stimme wird. Callback-fest: ein Vergleich.
    #[inline]
    pub fn von_index(i: usize) -> Stimme {
        match i {
            0 => Stimme::Kick,
            1 => Stimme::Snare,
            2 => Stimme::HiHat,
            3 => Stimme::Bass,
            n => Stimme::Frei((n.min(MAX_STIMMEN - 1) - STIMMEN) as u8),
        }
    }
}

/// Die Note, bei der ein Clip unverändert gelesen wird.
///
/// Dieselbe Vorgabe, die auch der gebaute Bass hat. Wer ein Sample auf die
/// Bass-Stimme legt und nichts an den Noten ändert, hört es also genau so, wie es
/// in der Datei steht.
pub const BASIS_NOTE: u8 = 36;

/// Grenzen des eigenen Tempos.
pub const MIN_BPM: f64 = 40.0;
pub const MAX_BPM: f64 = 220.0;

/// Zeitkonstante des Pegels einer Stimme, in Millisekunden.
///
/// Dieselbe wie bei den EQ-Bändern des Mixers und aus demselben Grund: Ein zugezogener Fader soll
/// satt einsetzen, aber nicht knacken.
pub(crate) const TAU_STIMME_MS: f32 = 12.0;

/// Wo der Fader einer Stimme ganz unten steht — und wirklich schweigt.
pub const STIMME_MIN_DB: f32 = -60.0;

/// Wo er ganz oben steht.
///
/// Über null hinaus, anders als beim Kanalfader eines Decks: Dieser Regler ist kein
/// Ausgang, sondern eine Balance zwischen vier Stimmen. Wer die Kick gegen die
/// HiHat stellen will, muss auch anheben können; hinter dem Sequenzer stehen
/// ohnehin sein eigener Pegel, der Summenregler und der Soft-Clip.
pub const STIMME_MAX_DB: f32 = 6.0;

/// Dezibel in den Faktor einer Stimme — mit echter Stille am Anschlag.
///
/// [`db_zu_linear`] rastet erst bei −120 dB auf null ein; −60 dB ergäben
/// 0,001. Das ist unhörbar, aber nicht null, und ein Fader, den jemand ganz
/// zuzieht, soll nicht „fast" schweigen.
pub fn stimme_faktor(db: f32) -> f32 {
    if !db.is_finite() || db <= STIMME_MIN_DB {
        0.0
    } else {
        db_zu_linear(db.min(STIMME_MAX_DB))
    }
}

/// Zwei Ziele und nicht zehn: Ein Filtersweg und ein Lautstärkeverlauf sind die
/// beiden Bewegungen, die ein Muster musikalisch verändern. Jedes zusätzliche Ziel
/// wäre eine Verzweigung mehr im Callback.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AutoZiel {
    /// Die Filterlage der Bass-Stimme. 0 klingt dumpf, 1 offen.
    BassFilter,
    /// Die Lautstärke des ganzen Sequenzers. 0 ist still, 1 der eingestellte Wert.
    Lautstaerke,
}

/// Eine Zwei-Punkt-Rampe über einen Ausschnitt des Taktes.
///
/// `wert(t) = von + (bis − von) · clamp((t − start) / laenge, 0, 1)`
#[derive(Debug, Clone, Copy)]
pub struct Automation {
    pub an: bool,
    pub ziel: AutoZiel,
    /// Wert am Anfang der Rampe, 0…1.
    pub von: f32,
    /// Wert am Ende, 0…1.
    pub bis: f32,
    /// Ab welchem Schritt sie läuft (0–15).
    pub start: u8,
    /// Über wie viele Schritte (1–16). 0 schaltet sie faktisch ab.
    pub laenge: u8,
}

impl Default for Automation {
    fn default() -> Self {
        Self {
            an: false,
            ziel: AutoZiel::BassFilter,
            von: 0.0,
            bis: 1.0,
            start: 0,
            laenge: SCHRITTE as u8,
        }
    }
}

/// Die Swing-Stellung, bei der das Raster gerade ist.
///
/// Fünfzig Prozent heisst: beide Sechzehntel eines Paares sind gleich lang.
pub const SWING_VORGABE: f32 = 0.5;

/// 75 % wäre ein punktiertes Achtel gegen ein Sechzehntel, 2/3 ist die Triole und
/// damit der übliche Shuffle.
pub const SWING_MAX: f32 = 0.75;

/// Wie weit Humanize den Anschlag höchstens schleppt, in Millisekunden.
///
/// Der Callback klemmt zusätzlich, aber der Bereich allein trägt schon.
pub const HUMANIZE_MS_MAX: f32 = 30.0;

/// Wie weit Humanize die Anschlagstärke höchstens streut, als Anteil.
pub const HUMANIZE_VELOCITY_MAX: f32 = 0.5;

/// Die Saat des Groove-Zufalls.
///
/// Fest und nicht aus der Uhr: Zwei Läufe desselben Musters erzeugen
/// dieselbe Folge, und ein Messunterschied ist damit immer eine echte
/// Änderung — dieselbe Begründung, die `Rauschen` in `stimmen.rs` schon
/// trägt. Ohne sie wäre ein gerendertes Muster mit Humanize nicht
/// reproduzierbar.
const GROOVE_SAAT: u32 = 0x9E37_79B9;

/// Wie oft die Rampe neu gerechnet wird, in Samples.
///
/// Nicht je Sample: Die Filterkoeffizienten kosten ein `tan()`, und bei 48 kHz
/// wären das 48 000 davon je Sekunde für eine einzige Stimme. Nicht je Schritt: Ein
/// Sweep in sechzehn Stufen zippert hörbar.
const AUTO_INTERVALL: u64 = 64;

/// Zwei. Ein Sprung in 1,3 ms ist als Knackser zu hören.
const AUTO_TAU_TAKTE: f32 = 2.0;

/// Zeitkonstante der Rampenglättung in Millisekunden, aus
/// [`AUTO_TAU_TAKTE`] und der Abtastrate.
fn auto_tau_ms(abtastrate: f32) -> f32 {
    1000.0 * AUTO_TAU_TAKTE * AUTO_INTERVALL as f32 / abtastrate.max(1.0)
}

/// Alles, was es je Spur gibt — an einer Stelle und in einem Stueck.
///
/// Echtzeit-Zone.
#[derive(Debug)]
pub struct Spurspeicher {
    /// Acht Muster-Plätze, je Stimme sechzehn Schritte.
    ///
    /// Die Kette braucht mehrere.
    ///
    /// Der Callback gibt hier nichts frei.
    muster: [Box<[[bool; SCHRITTE]]>; SLOTS],
    /// Welche Spur je Platz mindestens einen Schritt trägt.
    belegt_worte: [u64; SLOTS],
    /// Eine Tonhöhe je Schritt, für die Bass-Stimme.
    ///
    /// Keine Option, kein „null heisst Vorgabe". Jeder Schritt hat immer eine Note;
    /// beim Anlegen und bei [`Self::setze_bass_note`] bekommen alle denselben Wert.
    noten: [Box<[[u8; SCHRITTE]]>; SLOTS],
    /// Die Anschlagstärke je Stimme und Schritt, 1 bis 127.
    ///
    /// Anders als Tonhöhe und Länge hat jede Stimme eine Velocity: Ein
    /// leiser Hi-Hat-Schlag zwischen zwei lauten ist der halbe Groove.
    ///
    /// Die Skala ist die von MIDI (1–127), obwohl hier kein MIDI läuft: Sie
    /// ist die vertraute, und eine eigene zu erfinden hiesse, sie überall
    /// erklären zu müssen. 100 ist die Vorgabe — Platz nach oben und unten.
    velocity: [Box<[[u8; SCHRITTE]]>; SLOTS],
    /// Wie oft ein Schritt auslöst, 1 bis [`RATCHET_MAX`].
    ///
    /// Eine Zahl je Zelle, kein zweites Raster. Wert 1 ist die Vorgabe: Der Schritt
    /// löst einmal aus.
    ratchet: [Box<[[u8; SCHRITTE]]>; SLOTS],
    /// Wie viele Auslöser dieses Schritts einer Stimme noch ausstehen.
    ///
    /// 0 heisst: nichts wartet. Der erste Auslöser sitzt auf dem Schritt
    /// selbst und ist schon erledigt, wenn hier etwas steht.
    ratsche_rest: Box<[u8]>,
    /// Aus dieser Zahl und `ratsche_rest` folgt, der wievielte Auslöser als nächstes
    /// ansteht — absolut gerechnet, nie aufaddiert.
    ratsche_n: Box<[u8]>,
    /// Der Frame, in dem der Schritt dieser Stimme ausgelöst hat.
    /// Nullpunkt ihrer Ratschen.
    ratsche_start: Box<[u64]>,
    /// Die Schrittlänge zum Zeitpunkt ihres Auslösers, in Frames.
    ratsche_laenge: Box<[f64]>,
    /// Platz, Schrittposition und Humanize-Faktor je Stimme.
    ///
    /// Eine Ratsche gehört zu ihrem Schritt, nicht zu dem, der gerade
    /// klingen würde — sonst läse sie nach einem Kettenwechsel aus dem
    /// falschen Muster.
    ratsche_platz: Box<[usize]>,
    ratsche_pos: Box<[usize]>,
    ratsche_humanize: Box<[f32]>,
    /// Die Choke-Gruppe je Stimme, 0 bis [`CHOKE_GRUPPEN`].
    ///
    /// 0 heisst: keine Gruppe, und das ist die Vorgabe. Zwei Stimmen in
    /// derselben Gruppe schneiden einander ab — die geschlossene HiHat
    /// stoppt die offene.
    choke_gruppe: Box<[u8]>,
    /// Ein eigener Fader je Stimme.
    ///
    /// Der globale Pegel bleibt daneben stehen — er ist der Pegel des Instruments,
    /// diese vier sind seine Mischung.
    ///
    /// Geglättet und nicht gesprungen, wie jeder Pegel im Callback.
    stimme_gain: Box<[Glaetter]>,
    /// Welcher Klang auf welcher Spur liegt, samt seinem Zustand.
    ///
    /// Der Klang ist ein Wert, nicht der Index der Spur.
    klaenge: Box<[Klangzustand]>,
    /// Eine laufende Legacy-Stimme enthaelt Phase, Filter- und
    /// Huellkurvenhistorie. Sie zu kopieren wuerde eine neue Note mitten im
    /// alten Ton beginnen lassen. Diese Vorlagen werden nur bei Klang- und
    /// Parameterbefehlen geaendert und bleiben zwischen Anschlaegen still.
    klang_vorlagen: Box<[Klangzustand]>,
    /// Eine Verzoegerungsleitung je Spur — nur der Pluck benutzt sie.
    ///
    /// Belegt wird sie einmal, hier im Aufbau, im Steuer-Thread. Der Callback rechnet
    /// darin nur noch Indizes; er belegt nichts, gibt nichts frei und aendert die
    /// Groesse nie.
    leitungen: Box<[Leitung]>,
    /// Der abgeloeste Klang je Spur: Er klingt ueber [`CHOKE_MS`] aus, waehrend der
    /// neue schon spielt - dieselbe Rampe und derselbe Zaehler wie beim Choke. Ohne sie
    /// spraenge der Wert von voller Amplitude auf null.
    verklingend: Box<[Klangzustand]>,
    /// Wo die Ausklingrampe steht, 1,0 bis 0,0. `0,0` heisst: nichts zu tun.
    verklingend_rampe: Box<[f32]>,
    /// Der letzte Wert des gebauten Klangs je Seite, samt dem Rest eines abgelösten: der Haltewert, über den ein
    /// Ton ausklingt, dessen Leitung ein grosses Modell übernimmt ([`Sequenzer::loese_ab`]).
    letzter: Box<[(f32, f32)]>,
    /// Die Stufe hinter der Stimmensumme je Spur, 16 KiB je Platz. Gelesen wird ein Platz nur, wenn sein Bit in
    /// `Sequenzer::stufen_maske` steht.
    stufen: Box<[geraete::spurstufe::Spurstufe]>,
    /// Ein Kanalzug je Stimme: drei Bandregler und ein Filter-Sweep, dieselben
    /// Bausteine wie am Deck.
    ///
    /// Ein neutraler kostet nichts. Der Zug traegt seine eigene Umgehung; steht
    /// alles in der Mitte, ist er ein Bool-Vergleich je Stimme und Frame.
    zug: Box<[StimmenZug]>,
    /// Ein Audio-Clip je Stimme.
    ///
    /// Liegt einer auf, ersetzt er den gebauten Klang dieser Stimme.
    /// Nicht daneben: Zwei Klangquellen auf einer Spur wären zwei
    /// Bedeutungen für dasselbe Kästchen, und das Muster sagt nur, dass
    /// etwas klingt.
    clips: Box<[Clip]>,
}

impl Spurspeicher {
    /// Alle Felder sind gleich lang — sie entstehen in
    /// [`Self::neu`] aus derselben Zahl und werden nur gemeinsam
    /// ausgetauscht. Gefragt wird trotzdem immer hier und nicht an einem
    /// einzelnen Feld: Zwei Stellen, die dieselbe Laenge kennen, laufen
    /// irgendwann auseinander.
    #[inline]
    fn spuren(&self) -> usize {
        self.klaenge.len()
    }

    /// Roher Speicher für `spuren` Spuren — im Steuer-Pfad angelegt.
    ///
    /// Die Zahlenwerte darin sind Platzhalter, und das ist Absicht: Der Steuer-Pfad
    /// kennt die Abtastrate des laufenden Geräts nicht sicher, und eine zweite Stelle,
    /// die sie zu kennen glaubt, liefe irgendwann auseinander. Was zählt, ist der
    /// Platz.
    pub(crate) fn roh(spuren: usize) -> Self {
        Self::neu(spuren.clamp(1, MAX_STIMMEN), PLATZHALTER_RATE)
    }

    /// Richtet die Spuren ab `von` mit der richtigen Abtastrate ein.
    ///
    /// Echtzeit-Zone. Keine Allokation: Es werden nur schlichte
    /// Strukturen an ihren Platz geschrieben.
    fn richte_ein(&mut self, von: usize, abtastrate: f32) {
        let n = self.spuren();
        for i in von..n {
            self.stimme_gain[i] = Glaetter::neu(abtastrate, TAU_STIMME_MS, 1.0);
            self.klaenge[i] = Klangzustand::neu(Klangart::vorgabe(i), abtastrate);
            self.klang_vorlagen[i] = Klangzustand::neu(Klangart::vorgabe(i), abtastrate);
            self.zug[i] = StimmenZug::neu(abtastrate);
        }
    }

    /// Zieht die ersten `n` Spuren aus `alt` herüber.
    ///
    /// Echtzeit-Zone. Keine Allokation, kein `unwrap`, keine Panik.
    fn uebernimm(&mut self, alt: &mut Spurspeicher, n: usize) {
        let n = n.min(alt.spuren()).min(self.spuren());
        // Die Belegung der übernommenen Spuren; alles darüber ist frisch und leer.
        let uebernommen = u64::MAX
            .checked_shr(u64::BITS.saturating_sub(n.min(MAX_STIMMEN) as u32))
            .unwrap_or(0);
        for platz in 0..SLOTS {
            self.muster[platz][..n].copy_from_slice(&alt.muster[platz][..n]);
            self.noten[platz][..n].copy_from_slice(&alt.noten[platz][..n]);
            self.velocity[platz][..n].copy_from_slice(&alt.velocity[platz][..n]);
            self.ratchet[platz][..n].copy_from_slice(&alt.ratchet[platz][..n]);
            self.belegt_worte[platz] = alt.belegt_worte[platz] & uebernommen;
        }
        self.ratsche_rest[..n].copy_from_slice(&alt.ratsche_rest[..n]);
        self.ratsche_n[..n].copy_from_slice(&alt.ratsche_n[..n]);
        self.ratsche_start[..n].copy_from_slice(&alt.ratsche_start[..n]);
        self.ratsche_laenge[..n].copy_from_slice(&alt.ratsche_laenge[..n]);
        self.ratsche_platz[..n].copy_from_slice(&alt.ratsche_platz[..n]);
        self.ratsche_pos[..n].copy_from_slice(&alt.ratsche_pos[..n]);
        self.ratsche_humanize[..n].copy_from_slice(&alt.ratsche_humanize[..n]);
        self.choke_gruppe[..n].copy_from_slice(&alt.choke_gruppe[..n]);
        self.klaenge[..n].copy_from_slice(&alt.klaenge[..n]);
        self.klang_vorlagen[..n].copy_from_slice(&alt.klang_vorlagen[..n]);
        self.leitungen[..n].copy_from_slice(&alt.leitungen[..n]);
        self.verklingend[..n].copy_from_slice(&alt.verklingend[..n]);
        self.verklingend_rampe[..n].copy_from_slice(&alt.verklingend_rampe[..n]);
        self.letzter[..n].copy_from_slice(&alt.letzter[..n]);
        // Nur eine belegte oder ausblendende Stufe zieht um (16 KiB); eine freie bleibt, wo sie ist.
        for (neu, alt) in self.stufen.iter_mut().zip(alt.stufen.iter_mut()).take(n) {
            if !alt.frei() {
                core::mem::swap(neu, alt);
            }
        }
        // Was nicht `Copy` ist, wird verschoben. Was dabei an seiner alten Stelle
        // zurueckbleibt, ist eine leere Huelle - sie faellt im Steuer-Pfad, nicht hier.
        for i in 0..n {
            self.stimme_gain[i] = core::mem::replace(
                &mut alt.stimme_gain[i],
                Glaetter::neu(PLATZHALTER_RATE, TAU_STIMME_MS, 1.0),
            );
            self.zug[i] = core::mem::replace(&mut alt.zug[i], StimmenZug::neu(PLATZHALTER_RATE));
            self.clips[i] = core::mem::take(&mut alt.clips[i]);
        }
    }

    /// Der Speicher fuer [`MAX_STIMMEN`] Spuren, im Steuer-Pfad gebaut.
    fn neu(spuren: usize, abtastrate: f32) -> Self {
        let n = spuren.max(1);
        Self {
            muster: std::array::from_fn(|_| vec![[false; SCHRITTE]; n].into_boxed_slice()),
            // Leere Muster: kein Platz trägt eine Spur.
            belegt_worte: [0; SLOTS],
            // Dieselbe Vorgabe wie der Bass selbst: C2.
            noten: std::array::from_fn(|_| vec![[36u8; SCHRITTE]; n].into_boxed_slice()),
            velocity: std::array::from_fn(|_| {
                vec![[VELOCITY_VORGABE; SCHRITTE]; n].into_boxed_slice()
            }),
            // Einmal auslösen, keine Gruppe.
            ratchet: std::array::from_fn(|_| {
                vec![[RATCHET_VORGABE; SCHRITTE]; n].into_boxed_slice()
            }),
            ratsche_rest: vec![0; n].into_boxed_slice(),
            ratsche_n: vec![1; n].into_boxed_slice(),
            ratsche_start: vec![0; n].into_boxed_slice(),
            ratsche_laenge: vec![0.0; n].into_boxed_slice(),
            ratsche_platz: vec![0; n].into_boxed_slice(),
            ratsche_pos: vec![0; n].into_boxed_slice(),
            ratsche_humanize: vec![1.0; n].into_boxed_slice(),
            choke_gruppe: vec![0; n].into_boxed_slice(),
            // Startstellung: alle vier offen.
            stimme_gain: (0..n)
                .map(|_| Glaetter::neu(abtastrate, TAU_STIMME_MS, 1.0))
                .collect(),
            klaenge: (0..n)
                .map(|i| Klangzustand::neu(Klangart::vorgabe(i), abtastrate))
                .collect(),
            klang_vorlagen: (0..n)
                .map(|i| Klangzustand::neu(Klangart::vorgabe(i), abtastrate))
                .collect(),
            // Die Leitungen werden nur hier belegt.
            leitungen: leere_leitungen(n),
            // Nichts klingt aus, solange niemand gewechselt hat.
            verklingend: vec![Klangzustand::Stumm; n].into_boxed_slice(),
            verklingend_rampe: vec![0.0; n].into_boxed_slice(),
            letzter: vec![(0.0, 0.0); n].into_boxed_slice(),
            stufen: (0..n)
                .map(|_| geraete::spurstufe::Spurstufe::leer(abtastrate))
                .collect(),
            zug: (0..n).map(|_| StimmenZug::neu(abtastrate)).collect(),
            clips: (0..n).map(|_| Clip::default()).collect(),
        }
    }
}

/// Die Frist der Hand in Sekunden: So lange nach dem letzten Loslassen oder Pegel aus der Hand wartet der Satz eines
/// Musters höchstens auf die Tafel, die die Tat quittiert. Die Quittung kommt gewöhnlich nach Millisekunden; die Frist
/// ist das Netz für eine gescheiterte oder ausgebliebene Tat. Ein Abbruch (Regler wieder auf dem Wert des Satzes)
/// braucht sie nicht — sein Bit fällt schon an der Kante.
const HAND_FRIST_S: f64 = 8.0;

/// Der Sequenzer.
#[derive(Debug)]
pub struct Sequenzer {
    abtastrate: f64,
    /// Die einzige Uhr: zählt jeden ausgegebenen Frame.
    sample: u64,
    /// `None` heisst: noch keiner.
    letzter_schritt: Option<u64>,
    laeuft: bool,
    bpm: f64,

    /// Wie stark die ungeraden Sechzehntel schleppen — als fertiger Faktor `2s −
    /// 1`, 0…0,5.
    ///
    /// Nicht als Prozentzahl: Die Umrechnung aus der Reglerstellung ist eine
    /// Multiplikation und eine Subtraktion, und sie gehört in den
    /// Steuer-Pfad — dieselbe Aufteilung wie bei [`stimme_faktor`]. Der
    /// Callback multipliziert nur noch mit der Schrittlänge, einmal je
    /// Sechzehntel.
    swing: f32,
    /// Wie weit Humanize den Anschlag höchstens nach hinten schiebt, in Frames.
    ///
    /// Schon in Frames und nicht in Millisekunden: Die Abtastrate steht
    /// beim Bauen fest und ändert sich nie, also wird einmal beim Setzen
    /// umgerechnet statt bei jedem Schritt.
    humanize_frames: f32,
    /// Wie weit Humanize die Anschlagstärke streut, als Anteil 0…0,5.
    humanize_velocity: f32,
    /// Die Zufallsquelle für Swing und Humanize.
    ///
    /// Eine eigene neben denen der Stimmen, nicht die der HiHat: Wer sie
    /// teilte, änderte das Rauschen der HiHat, sobald jemand Humanize
    /// aufdreht — und ein Klang hinge dann an einem Regler, der ihn nichts
    /// angeht.
    groove: stimmen::Rauschen,

    /// Der Schritt, dessen Versatz schon gezogen ist und der noch nicht
    /// ausgelöst hat. `None` heisst: nichts wartet.
    ///
    /// Ohne diesen Merker würfelte Humanize in jedem Frame neu, solange der
    /// Auslöser noch aussteht — der Versatz wäre dann kein Versatz, sondern
    /// ein Zufallsfilter, der irgendwann zufällig durchlässt.
    geplanter_schritt: Option<u64>,
    /// Ab welchem Sample der wartende Schritt auslöst. Eine reine
    /// Frame-Zahl: Der Auslöser vergleicht, er rechnet nicht.
    geplant_ab: u64,
    /// Der Stärkefaktor, den Humanize für den wartenden Schritt gezogen hat.
    /// 1,0 heisst: unverändert.
    geplante_staerke: f32,
    /// Eine Rampe je Muster-Platz. Sie gehört zum Muster, nicht zum Gerät:
    /// Wer ein Muster in die Kette hängt, bekommt seine Bewegung mit.
    automation: [Automation; SLOTS],
    /// Der Lautstärkefaktor aus der Rampe, 0…1 — geglättet.
    ///
    /// Je Sample geführt, denn dort wird er auch verbraucht (die Summe wird
    /// damit multipliziert). Zeitkonstante [`AUTO_TAU_TAKTE`].
    auto_gain: Glaetter,
    /// Der Filterfaktor aus der Rampe — als Exponent zur Basis zwei und
    /// geglättet.
    ///
    /// Der Exponent und nicht der Faktor: Frequenz wird in Oktaven gehört. Ein
    /// linear geglätteter Faktor liefe die untere Hälfte des Wegs zu schnell und die
    /// obere zu langsam — derselbe Grund, aus dem die Rampe selbst logarithmisch
    /// abgebildet wird.
    auto_filter_log2: Glaetter,
    /// Siehe [`AUTO_INTERVALL`].
    auto_sample: u64,

    /// Alles, was es je Spur gibt.
    ///
    /// Damit die Spurzahl wachsen kann, laesst sich dieser Speicher als ein Stueck
    /// tauschen
    ///
    /// — angelegt im Steuer-Pfad, hereingereicht per Ringbuffer, weggegeben ueber den
    /// Muellring.
    spur: Spurspeicher,
    /// Laufende Legacyquellen und Kanalzüge; reine Bitpflege im Callback.
    render_mask: u64,
    /// Die feste Legacy-Bank in `spur.klaenge`/`spur.clips` bleibt fuer den
    /// 16-Step-Pfad erhalten; beide Wege treffen sich vor demselben Kanalzug.
    instanzstimmen: Stimmenverwaltung,
    /// Welcher Platz gerade bearbeitet wird. Nicht zwingend derselbe,
    /// der klingt: Man baut das nächste Muster, während das aktuelle läuft.
    bearbeitet: usize,

    /// Die Notenlänge je Schritt, in Sechzehnteln.
    ///
    /// 1 heisst „einen Schritt lang", 4 heisst „einen Schlag". Die Zahl ist
    /// tempobezogen und nicht in Samples: Wer das Tempo ändert, will nicht plötzlich
    /// andere Notenlängen.
    gates: [[u8; SCHRITTE]; SLOTS],

    /// Der früheste Frame, an dem irgendeine Ratsche ansteht.
    ///
    /// `u64::MAX` heisst: keine. Damit kostet der ganze Mechanismus je
    /// Frame genau einen Vergleich `sample >= ratsche_naechst` — vier
    /// Vergleiche je Frame wären vier zu viel für etwas, das die Vorgabe
    /// nie benutzt.
    ratsche_naechst: u64,

    choke_pro_frame: f32,

    /// Die Kette: je Glied ein Platz und wie oft er läuft.
    ///
    /// `wiederholungen == 0` heisst „Glied übersprungen" — so lässt sich ein
    /// Teil stummschalten, ohne die Kette umzubauen.
    kette: [(u8, u8); KETTE_MAX],
    /// 0 heisst: keine Kette, dann läuft nur der bearbeitete Platz in Schleife.
    ketten_laenge: usize,
    /// Welches Glied gerade klingt.
    glied: usize,
    /// Die wievielte Wiederholung dieses Glieds gerade läuft.
    durchlauf: u8,
    /// Grundpegel der Stimmen. Der bedienbare Pegel wird im Mixer gerampt —
    /// hier steht nur der feste Anteil, damit drei Stimmen nicht übersteuern.
    gain: f32,

    /// Ein Effektpaar für alle Stimmen, mit einem Send je Stimme.
    ///
    /// Kein Insert je Stimme: Acht Instanzen kosteten viermal so viel und
    /// ergäben acht Hallräume statt einem. Die Begründung steht in
    /// `stimmenfx.rs`; umgangen per Vorgabe, und dann ein Bool-Vergleich
    /// je Frame.
    stimmenfx: StimmenFx,
    /// Der Mix: Ducker vom Kick-Anschlag, Raum und Delay mit eigenem Send je Spur, Return-Hochpass,
    /// Summenkette. Alles aus per Vorgabe und dann bitgleich (`mix.rs`). Geboxt, weil Summenkette und
    /// Sendbusse feste Felder von rund 16 KB sind.
    mix: Box<mix::Mix>,
    /// Pan, Breite und Weite je Stimme. Vorgabe Mitte und unverbreitert — dann steht
    /// keine Spur in seiner Maske, und die Mischschleife ruft ihn nicht.
    bild: Stereobild,
    effektfolgen: [super::effektfolge::KanalFolge; MAX_STIMMEN],
    /// Die Epoche der Zeitlinie, deren Lauf gerade spielt.
    lauf_epoche: u32,
    /// Wo der Lauf steht: der Schlag an einem Frame der Ereignisleitung. Jedes Paket bringt den nächsten Anker mit,
    /// dazwischen zählt [`Self::laufschlag`]. Takttor, Bewegungen und jede Gerätestimme im Takt lesen diese eine Zahl;
    /// über die Schleife läuft sie weiter, live wie im Render.
    lauf_anker: (f64, u64),
    /// Wo eine Taste klingt ([`Self::stelle_taste`]): Sie kommt zwischen zwei Blöcken und setzt mit dem nächsten ein. Hier
    /// steht dessen erster Frame auf der Uhr der Ereignisleitung, daneben die Länge des laufenden Blocks.
    tastenframe: u64,
    blocklaenge: u32,
    /// Es läuft kein Stück: vor dem ersten Start und nach dem Stopp.
    ohne_lauf: bool,

    /// Platz ist für [`MAX_STIMMEN`] reserviert; betreten wird in jeder
    /// Schleife nur `0..aktive_stimmen`. Eine ruhende Stimme kostet
    /// deshalb nichts — nicht einen Schleifendurchlauf, nicht einen
    /// Glätter-Schritt. Dieselbe Bauart wie `aktive_kanaele` im Mixer.
    aktive_stimmen: usize,

    /// Bis wohin gerechnet wird — immer mindestens
    /// [`Self::aktive_stimmen`].
    ///
    /// Eine weggenommene Stimme verschwindet nicht im selben Frame: Sie klingt aus und
    /// fällt erst dann aus der Summe. Ohne diese zweite Grenze wäre „Stimme weg" ein
    /// Sprung von voller Amplitude auf null, also ein Klick.
    ausklang_stimmen: usize,
    live_budget: livebudget::LiveBudget,
    /// Die Instanzsummen je Spur des letzten Frames mit Instanzen und ihre Maske — fest im Sequenzer statt je Frame
    /// ein genulltes Stapelfeld; genullt werden nur die Plätze der vorigen Maske.
    instanz_summen: [f32; MAX_STIMMEN],
    /// Dieselben Summen für die rechte Seite. Eine Monostimme addiert in beide Felder
    /// denselben Wert.
    instanz_summen_r: [f32; MAX_STIMMEN],
    instanz_maske: u64,
    /// Der Laufzeitblock der Gerätestimmen: je Spur die Werte in der Reihenfolge ihrer
    /// Parametertafel. Fest und vorallokiert (64 × 192 B: 48 Werte); die 16 Plätze der
    /// alten Klangarten bleiben davon unberührt.
    geraet_werte: [[f32; geraete::GERAET_PARAM_MAX]; MAX_STIMMEN],
    geraet_art: [Option<geraete::GeraeteStimme>; MAX_STIMMEN],
    /// Die Spuren mit einer Stufe hinter der Stimmensumme, auch mit einer, die noch ausblendet.
    stufen_maske: u64,
    /// Spuren, deren Reglerzeile ihre laufenden Instanzen noch nicht kennen, Bit `i` = Spur `i`. Der nächste Frame gibt
    /// jede genau einmal weiter ([`Self::regler_uebergeben`]) — gleich, wie viele Ereignisse, Einträge eines
    /// Klangsatzes oder Live-Werte sie davor geändert haben.
    regler_offen: u64,
    /// Die Saat je Gerätespur aus dem letzten Satz (`GeraeteEintrag::saat`), 0 = keine.
    geraet_saat: [u32; MAX_STIMMEN],
    /// Der laufende Rauschstrom je Gerätespur: Jeder Schlag nimmt den nächsten Wert. Sprung und Stopp stellen ihn
    /// wieder auf die Saat, damit ein Lauf und sein Render dieselben Schläge hören; der Schleifenpunkt nicht — der
    /// Render zieht dort auch einfach weiter.
    geraet_rausch: [u32; MAX_STIMMEN],
    /// Die laufenden Reglerfahrten: fest, rund 1,4 KiB. Sie überlagern `geraet_werte`, ohne die Zeile zu ändern —
    /// ausserhalb der Fahrt gilt der Reglerwert der Spur. Ohne Fahrt kostet sie einen Vergleich je Frame.
    fahrten: fahrten::Fahrten,
    /// Die laufenden Fahrten auf Effektregler; ihre Werte gehen in `effektfolgen`.
    fx_fahrten: FxFahrten,
    /// Die Tafel „Klang je Muster“: je Musterplatz ein vollständiger Klangsatz der Gerätespuren. `None`, solange
    /// das Projekt keinen eigenen Klang je Muster trägt — dann gibt es auch kein Planereignis `Klang`.
    klang_tafel: Option<Box<geraete::KlangTafel>>,
    /// Der zuletzt angewendete Platz der Tafel; eine Tafel mit `sofort` wendet ihn beim Eintreffen an.
    klang_platz: Option<u8>,
    /// Live-Werte der Geräteregler: Ein Wert aus `seqGeraetParam` gleitet über den Abstand der Werte in die Zeile,
    /// statt zu springen. Fest, rund 1 KiB; ohne Live-Wert ein Vergleich je Frame.
    live_rampen: live_rampe::LiveRampen,
    /// Die Hand am Regler: je Spur ein Bit je Platz der Tafel. Ein gehaltener Regler ist von der Fahrt ausgenommen,
    /// solange die Hand greift („Touch“); in die Bahn wird nichts geschrieben.
    geraet_griff: [u64; MAX_STIMMEN],
    /// Die losgelassene Hand, bis eine Tafel sie quittiert: je Spur ein Bit je Platz der Tafel. Lässt die Hand einen
    /// Regler los, folgt die Tat `geraetWerte {muster}` über den Steuerpfad; bis deren Tafel
    /// ([`Self::setze_klang_tafel`]) da ist, übergeht der Satz eines Musters ([`Self::wende_klang_platz`]) den
    /// Regler weiter. Jede Tafel löscht alle Bits.
    klang_nachlauf: [u64; MAX_STIMMEN],
    /// Der Spurpegel aus der Hand: Bit `i` = Stimme `i`. Bis zur nächsten Tafel übergeht der Satz eines Musters
    /// ihren Pegel. Ohne Tafel liest niemand das Feld.
    pegel_hand: u64,
    /// Die Hand am Pegel: Bit `i` = Stimme `i`. Solange es steht, setzt kein Punkt einer Pegelbahn
    /// ([`Self::setze_stimme_gain_aus_bahn`]) und kein Satz eines Musters ([`Self::wende_klang_platz`]) den Pegel
    /// der Stimme zurück. Fällt mit dem Loslassen, am Verbindungsende, bei Stopp und ersetztem Plan.
    pegel_griff: u64,
    /// Der Pegel je Stimme ohne Bahn: Klangladen, der Satz eines Musters, die Hand. Er gilt wieder, sobald die
    /// Pegelbahn der Stimme endet.
    pegel_grund: [f32; MAX_STIMMEN],
    /// Die Stimmen, deren Pegel gerade eine Bahn führt, ein Bit je Stimme.
    pegel_bahn: u64,
    /// Der Pegel liegt hinter den Effekten der Spur — eine ausgeblendete Hallfahne würde sonst mit dem Stopp plötzlich
    /// laut.
    pegel_wartet: u64,
    /// Die Frist der Hand in Frames. Jedes Loslassen und jeder Pegel aus der Hand startet sie neu ([`HAND_FRIST_S`]);
    /// 0 = keine.
    hand_frist: u32,
    /// Bis der neue Plan ohne die Bahn läuft, verwirft der Sequenzer die Strecken und Punkte genau dieser Bahn.
    ruhen: ruhe::Ruhen,
    /// Restlänge des Gates je Spur im alten 16-Schritt-Raster, in Frames (0 = kein Rastergate offen). Das Raster gibt
    /// Gerätestimmen mit Tonhöhe (Charon, Lethe) kein Note-Off; diese Zahl schliesst ihr Gate nach der Notenlänge des
    /// Schritts (`gates`, ganze Sechzehntel), wie `laenge` es für die gebauten Klänge mit Tonhöhe tut.
    geraet_gate_rest: [u32; MAX_STIMMEN],
    /// Die Tabellen der Metallbank für diese Abtastrate, einmal im Steuerpfad gerechnet, im Callback nur
    /// gelesen.
    metall: &'static geraete::metallbank::Metalltabellen,
    /// Die Tafeln der Thanatos-Metallstimmen, einmal im Steuerpfad gerechnet, im Callback nur gelesen.
    thanatos: &'static geraete::ThanatosTafeln,
    /// Der absolute Frame des Ereignisses, das gerade angewendet wird ([`Self::setze_ereignisframe`]). Zusammen mit
    /// `lauf_anker` ergibt er die Stelle im Lauf, aus der die Geräte Takt und Metallphasen rechnen
    /// ([`Self::frame_im_lauf`]).
    ereignisframe: u64,
    /// Die Silbe des nächsten Anschlags, ab 1 (0: keine), und die Länge seiner Note in Ticks ([`Self::setze_silbe`]).
    silbe: (u8, u32),
    anschlaege: [(u32, u64); MAX_STIMMEN],
    /// Live immer `false`.
    busse_extern: bool,
}

/// Was die Mischschleife je Frame über alle Spuren sammelt.
#[derive(Debug, Clone, Copy, Default)]
struct Busakku {
    /// Alle Spuren; läuft der Clubfilter, nur die, die an ihm vorbeigehen.
    summe: (f32, f32),
    /// Die Spuren, die durch den Clubfilter gehen. Leer, solange ihn niemand braucht.
    gefiltert: (f32, f32),
    fx: (f32, f32),
    raum: (f32, f32),
    delay: (f32, f32),
    glanz: (f32, f32),
}

/// Zählt einen Frame zu einer Summe.
#[inline]
fn dazu(summe: &mut (f32, f32), (links, rechts): (f32, f32), faktor: f32) {
    summe.0 += links * faktor;
    summe.1 += rechts * faktor;
}

/// Was eine Spur je Frame zieht, auch wenn sie schweigt: Eine Rampe, die nur unter Ton liefe, begänne beim nächsten
/// Anschlag hörbar von vorn.
#[derive(Debug, Clone, Copy)]
struct Spurzug {
    /// Send in Effektpaar, Raum, Delay, Glanz.
    sends: [f32; 4],
    /// Zugpegel und Tor der Mixerseite; `None` auf 0 dB und offen.
    zug: Option<f32>,
    /// Breite, Pan und Weite; `None` auf der Vorgabe.
    bild: Option<stereobild::Bildwerte>,
}

/// Der Weg einer Spur vom Fader in die Busse, für einen Frame. Die Mischschleife am Pult und der Render
/// ([`Sequenzer::busse_nach_kanal`]) gehen ihn beide, Schritt für Schritt: [`Self::neu`] einmal je Frame,
/// [`Self::zieh`] je Spur, [`Self::spur`] je klingender Spur, zuletzt [`Sequenzer::busse_schliessen`]. Was hier steht,
/// klingt darum im Render wie am Pult.
#[derive(Debug, Clone, Copy)]
struct Wege {
    /// Ob Effektpaar, Raum, Delay und Glanz laufen.
    an: [bool; 4],
    /// Die Kurve des Duckers in diesem Frame. Die Anschläge dieses Frames sind schon gefallen.
    duck_hoehe: f32,
    filter: Filterweg,
}

impl Wege {
    #[inline]
    fn neu(stimmenfx: &StimmenFx, mix: &mut Mix) -> Self {
        Self {
            an: [
                !stimmenfx.umgangen(),
                mix.raum_an(),
                mix.delay_an(),
                mix.glanz_an(),
            ],
            duck_hoehe: mix.kurve_naechstes(),
            filter: {
                mix.stellung_schritt();
                mix.clubfahrt_schritt();
                mix.filterweg()
            },
        }
    }

    #[inline]
    fn zieh(
        &self,
        i: usize,
        stimmenfx: &mut StimmenFx,
        mix: &mut Mix,
        bild: &mut Stereobild,
    ) -> Spurzug {
        let [fx, raum, delay, glanz] = self.an;
        Spurzug {
            sends: [
                if fx { stimmenfx.send_naechstes(i) } else { 0.0 },
                if raum {
                    mix.send_raum_naechstes(i)
                } else {
                    0.0
                },
                if delay {
                    mix.send_delay_naechstes(i)
                } else {
                    0.0
                },
                if glanz {
                    mix.send_glanz_naechstes(i)
                } else {
                    0.0
                },
            ],
            zug: mix.zug_naechstes(i),
            bild: bild.gestellt(i).then(|| bild.naechstes(i)),
        }
    }

    /// Eine Spur hinter Kanal und Fader: Breite, Pan und Weite, Ducker, Zug, dann in Summe und Sends.
    #[inline]
    fn spur(
        &self,
        i: usize,
        (links, rechts): (f32, f32),
        zug: Spurzug,
        bild: &mut Stereobild,
        mix: &mut Mix,
        akku: &mut Busakku,
    ) -> (f32, f32) {
        let (links, rechts) = match zug.bild {
            Some(werte) => bild.legen(i, werte, links, rechts),
            None => (links, rechts),
        };
        // Der Ducker je Spur nach dem Fader, vor Summe und Sends. Ein Ziel mit Tiefe 0 rechnet nichts.
        let ton = if links == 0.0 && rechts == 0.0 {
            (links, rechts)
        } else {
            mix.duck(i, self.duck_hoehe, links, rechts)
        };
        // Zugpegel und Tor hinter dem Ducker; ohne Faktor Bit für Bit unverändert.
        let ton = match zug.zug {
            Some(g) => (ton.0 * g, ton.1 * g),
            None => ton,
        };
        mix.messe_spur(i, ton.0, ton.1);
        mix.hoere_fuehrung(i, ton.0, ton.1);
        match self.filter {
            Filterweg::Aus => dazu(&mut akku.summe, ton, 1.0),
            Filterweg::Nebenher => {
                dazu(&mut akku.summe, ton, 1.0);
                dazu(&mut akku.gefiltert, ton, 1.0 - mix.vorbei_naechstes(i));
            }
            Filterweg::An => {
                let vorbei = mix.vorbei_naechstes(i);
                dazu(&mut akku.summe, ton, vorbei);
                dazu(&mut akku.gefiltert, ton, 1.0 - vorbei);
            }
        }
        // Der Send greift nach Kanalzug, Fader und Pan ab: Wer eine Stimme leiser zieht oder ihr die Bässe nimmt, will
        // das auch im Hall haben, und der Raum folgt der Stimme, die ihn auslöst.
        let eingaenge = [
            &mut akku.fx,
            &mut akku.raum,
            &mut akku.delay,
            &mut akku.glanz,
        ];
        for ((eingang, an), send) in eingaenge.into_iter().zip(self.an).zip(zug.sends) {
            if an {
                dazu(eingang, ton, send);
            }
        }
        ton
    }
}

/// Die Abtastrate, mit der roher Spurspeicher gebaut wird.
///
/// Sie klingt nie: Jede Spur darin wird entweder vom Callback überschrieben
/// ([`Spurspeicher::richte_ein`]) oder von der alten überschrieben
/// ([`Spurspeicher::uebernimm`]). Sie muss nur gültig sein, damit die
/// Klänge sich überhaupt bauen lassen — 48 kHz ist die verbreitetste.
const PLATZHALTER_RATE: f32 = 48_000.0;

/// Leere Verzoegerungsleitungen, auf dem Haufen gebaut.
///
/// Ueber einen `Vec` und nicht ueber `Box::new([[0.0; N]; M])`: Letzteres
/// legt die 512 KiB erst auf dem Stack an und schiebt sie dann hinueber — im
/// Debug-Build wirklich, nicht nur auf dem Papier. Hier entsteht nur ein
/// Element von 64 KiB als Vorlage.
fn leere_leitungen(spuren: usize) -> Box<[Leitung]> {
    vec![[0.0f32; PLUCK_LEITUNG]; spuren.max(1)].into_boxed_slice()
}

/// Ob ein Klang seinen Zustand in der Leitung seines Platzes trägt.
fn traegt_leitung(art: Klangart) -> bool {
    matches!(art, Klangart::Geraet(g) if g.merkmale().leitung)
}

/// Kopiert eine Musterreihe von einem Platz auf einen anderen.
///
/// Echtzeit-Zone. Keine Allokation, keine Panik.
#[inline]
fn kopiere_reihe<T: Copy>(feld: &mut [Box<[T]>; SLOTS], von: usize, nach: usize) {
    if von == nach || von >= SLOTS || nach >= SLOTS {
        return;
    }
    let (links, rechts) = feld.split_at_mut(von.max(nach));
    let (quelle, ziel): (&[T], &mut [T]) = if von < nach {
        (&links[von], &mut rechts[0])
    } else {
        (&rechts[0], &mut links[nach])
    };
    let n = quelle.len().min(ziel.len());
    ziel[..n].copy_from_slice(&quelle[..n]);
}

/// Das Monoabbild zweier Seiten.
///
/// Gleiche Seiten werden nicht gerechnet, sondern durchgereicht — Bit für Bit,
/// auch `-0.0`. Verschiedene Seiten werden gemittelt.
#[inline]
pub fn mono_aus(links: f32, rechts: f32) -> f32 {
    if links.to_bits() == rechts.to_bits() {
        links
    } else {
        (links + rechts) * 0.5
    }
}

impl Sequenzer {
    /// Ein Sequenzer mit [`STARTSPUREN`] Spuren.
    pub fn neu(abtastrate: f32) -> Self {
        Self::neu_mit_spuren(STARTSPUREN, abtastrate)
    }

    /// Ein Sequenzer mit so vielen Spuren, wie der Aufrufer braucht.
    ///
    /// Nur im Steuer-Pfad: Hier wird alloziert. Der Offline-Render
    /// braucht ihn, weil er ein Muster mit allen Spuren nachbauen muss, die
    /// die Datei trägt — ein Sequenzer mit acht Plätzen liesse die neunte
    /// still weg.
    pub fn neu_mit_spuren(spuren: usize, abtastrate: f32) -> Self {
        Self {
            abtastrate: f64::from(abtastrate.max(1.0)),
            sample: 0,
            letzter_schritt: None,
            laeuft: false,
            bpm: 128.0,
            // Gerade, still, unverändert.
            swing: 0.0,
            humanize_frames: 0.0,
            humanize_velocity: 0.0,
            groove: stimmen::Rauschen::neu(GROOVE_SAAT),
            geplanter_schritt: None,
            geplant_ab: 0,
            geplante_staerke: 1.0,
            spur: Spurspeicher::neu(spuren.clamp(1, MAX_STIMMEN), abtastrate),
            render_mask: 0,
            instanzstimmen: Stimmenverwaltung::neu(abtastrate),
            bearbeitet: 0,
            gates: [[1; SCHRITTE]; SLOTS],
            ratsche_naechst: u64::MAX,
            choke_pro_frame: 1.0 / (CHOKE_MS * 0.001 * abtastrate.max(1.0)),
            automation: [Automation::default(); SLOTS],
            auto_gain: Glaetter::neu(abtastrate, auto_tau_ms(abtastrate), 1.0),
            // Im Kontrolltakt geführt, also mit dessen Rate gebaut.
            auto_filter_log2: Glaetter::neu(
                abtastrate / AUTO_INTERVALL as f32,
                auto_tau_ms(abtastrate),
                0.0,
            ),
            auto_sample: 0,
            // Ein Glied auf Vorgabe heisst „Platz 1, einmal" und nicht „Platz 1, nullmal".
            // Solange `ketten_laenge` null ist, liest ohnehin niemand diese Zahlen.
            kette: [(0, 1); KETTE_MAX],
            ketten_laenge: 0,
            glied: 0,
            durchlauf: 0,
            gain: SEQ_GRUNDPEGEL,
            // Umgangen, mit allen acht Sends auf null.
            stimmenfx: StimmenFx::neu(abtastrate),
            // Alles aus; das Tempo ist dasselbe Starttempo wie `bpm` oben.
            mix: Box::new(mix::Mix::neu(abtastrate, 128.0)),
            bild: Stereobild::neu(abtastrate),
            effektfolgen: std::array::from_fn(|_| super::effektfolge::KanalFolge::default()),
            lauf_epoche: 0,
            lauf_anker: (0.0, 0),
            tastenframe: 0,
            blocklaenge: 0,
            ohne_lauf: true,
            aktive_stimmen: VORGABE_STIMMEN,
            ausklang_stimmen: VORGABE_STIMMEN,
            live_budget: livebudget::LiveBudget::neu(f64::from(abtastrate.max(1.0))),
            instanz_summen: [0.0; MAX_STIMMEN],
            instanz_summen_r: [0.0; MAX_STIMMEN],
            instanz_maske: 0,
            geraet_werte: [[0.0; geraete::GERAET_PARAM_MAX]; MAX_STIMMEN],
            geraet_art: [None; MAX_STIMMEN],
            stufen_maske: 0,
            regler_offen: 0,
            geraet_saat: [0; MAX_STIMMEN],
            geraet_rausch: [0; MAX_STIMMEN],
            fahrten: fahrten::Fahrten::neu(),
            fx_fahrten: FxFahrten::neu(),
            klang_tafel: None,
            klang_platz: None,
            live_rampen: live_rampe::LiveRampen::neu(abtastrate),
            geraet_griff: [0; MAX_STIMMEN],
            klang_nachlauf: [0; MAX_STIMMEN],
            pegel_hand: 0,
            pegel_griff: 0,
            pegel_grund: [1.0; MAX_STIMMEN],
            pegel_bahn: 0,
            pegel_wartet: 0,
            hand_frist: 0,
            ruhen: ruhe::Ruhen::neu(),
            geraet_gate_rest: [0; MAX_STIMMEN],
            metall: geraete::metallbank::Metalltabellen::fuer(abtastrate),
            thanatos: geraete::thanatos_tafeln(),
            ereignisframe: 0,
            silbe: (0, 0),
            anschlaege: [(0, 0); MAX_STIMMEN],
            busse_extern: false,
        }
    }

    /// Offline: Die Busse folgen dem kanonischen Kanal des Plans ([`Self::busse_nach_kanal`]). Nur
    /// `mustervorhoeren::bereite_stimmen` stellt das, vor dem ersten Frame; der Live-Sequenzer nie.
    pub(crate) fn setze_busse_extern(&mut self) {
        self.busse_extern = true;
    }

    /// Tauscht den Spurspeicher gegen einen grösseren.
    ///
    /// Echtzeit-Zone. Keine Allokation.
    pub fn tausche_spuren(&mut self, mut kasten: Box<Spurspeicher>) -> Box<Spurspeicher> {
        let alt_n = self.spur.spuren();
        if kasten.spuren() > alt_n {
            kasten.richte_ein(alt_n, self.abtastrate as f32);
            kasten.uebernimm(&mut self.spur, alt_n);
            core::mem::swap(&mut *kasten, &mut self.spur);
        }
        kasten
    }

    /// Geklemmt auf `1..=MAX_STIMMEN`.
    ///
    /// Eine weggenommene Stimme klingt aus, sie wird nicht abgeschnitten. Ein
    /// laufender Clip bekommt die Choke-Rampe, die gebauten Stimmen haben ihre eigene
    /// Hüllkurve.
    pub fn setze_stimmen_zahl(&mut self, anzahl: u8) {
        // Geklemmt am wirklich vorhandenen Platz und nicht an der Decke. Wer mehr will,
        // bekommt vom Steuer-Pfad erst einen grösseren Speicher und dann diese Zahl.
        let neu = usize::from(anzahl).clamp(1, self.spur.spuren());
        let alt = self.aktive_stimmen;
        self.aktive_stimmen = neu;
        // Wer wieder wächst, rechnet sofort wieder mit.
        self.ausklang_stimmen = self.ausklang_stimmen.max(neu);
        if neu >= alt {
            return;
        }
        self.instanzstimmen.beende_spuren_ab(neu);
        self.ausklang_stimmen = self.ausklang_stimmen.max(alt);
        let takt = self.choke_pro_frame;
        for i in neu..alt {
            // Acht Millisekunden linear auf exakt null — dieselbe Rampe, mit der die
            // geschlossene HiHat die offene abschneidet. Sie erreicht die Null wirklich, und
            // deshalb findet der Clip danach Ruhe.
            self.spur.clips[i].choke(takt);
            self.spur.ratsche_rest[i] = 0;
            // Und ihr Send in das Effektpaar - sofort zu, nicht gerampt.
            self.stimmenfx.stimme_weg(i);
            // Und ihre Sends in Raum und Delay, aus demselben Grund.
            self.mix.stimme_weg(i);
            // Und ihre Pan- und Breitenrampe, aus demselben Grund: sofort ans Ziel, weil sie
            // ab hier niemand mehr zieht.
            self.bild.stimme_weg(i);
        }
        self.ratsche_naechst = self.naechste_ratsche();
    }

    pub fn aktive_stimmen(&self) -> usize {
        self.aktive_stimmen
    }

    /// Der Wert ist der fertige Faktor `2s − 1` aus der Reglerstellung `s`, also 0
    /// bei 50 % und 1/3 bei zwei Dritteln.
    ///
    /// Callback-fest: ein Vergleich und eine Zuweisung. Ein nicht-endlicher Wert wird
    /// verworfen statt weitergereicht.
    #[inline]
    pub fn setze_swing(&mut self, faktor: f32) {
        if faktor.is_finite() {
            self.swing = faktor.clamp(0.0, 2.0 * SWING_MAX - 1.0);
        }
    }

    /// `ms` ist die Streuung des Auslösers in Millisekunden, `velocity` der Anteil, um
    /// den die Stärke schwanken darf.
    ///
    /// Humanize schleppt, es eilt nie: Der gezogene Versatz ist immer ≥ 0.
    /// Vorzuziehen bräuchte eine Vorverzögerung des ganzen Instruments und damit echte
    /// Latenz gegen die Decks.
    #[inline]
    pub fn setze_humanize(&mut self, ms: f32, velocity: f32) {
        if ms.is_finite() {
            self.humanize_frames =
                ms.clamp(0.0, HUMANIZE_MS_MAX) * 0.001 * (self.abtastrate as f32);
        }
        if velocity.is_finite() {
            self.humanize_velocity = velocity.clamp(0.0, HUMANIZE_VELOCITY_MAX);
        }
    }

    /// Um so viele Frames klingt der Sequenzer hinter seiner Zeitlinie: die Verzögerung seiner Summenkette, null ohne
    /// sie.
    #[inline]
    pub fn verzug_frames(&self) -> u32 {
        self.mix.verzug_frames()
    }

    /// Eine Zufallszahl aus 0…1 — eine Ziehung, keine Allokation.
    ///
    /// [`stimmen::Rauschen`] liefert −1…1; der Betrag einer Gleichverteilung
    /// um null ist wieder gleichverteilt, also genügt `abs()`. Kein zweiter
    /// Generator, keine Tabelle, kein `rand`.
    #[inline]
    fn wuerfel(&mut self) -> f32 {
        self.groove.naechstes().abs()
    }

    /// Startet den Sequenzer beim nächsten Schritt.
    pub fn starte(&mut self) {
        if !self.laeuft {
            self.sample = 0;
            self.letzter_schritt = None;
            // Auch der Groove faengt von vorn an: Zweimal Start auf demselben Muster ergibt
            // zweimal denselben Lauf, und genau das macht einen Render mit Humanize
            // reproduzierbar.
            self.groove = stimmen::Rauschen::neu(GROOVE_SAAT);
            self.geplanter_schritt = None;
            self.geplant_ab = 0;
            self.geplante_staerke = 1.0;
            self.lauf_beginnt();
            // Und die Ratschen des letzten Laufs sind erledigt: Ihr Nullpunkt zeigt auf einen
            // Zaehler, den `sample = 0` gerade hinter sich gelassen hat.
            self.ratsche_naechst = u64::MAX;
            self.spur.ratsche_rest.fill(0);
            // Die Kette faengt ebenfalls von vorn an: Wer auf Start drueckt,
            // will das Stueck vom Anfang, nicht dort, wo es zuletzt aufhoerte.
            self.glied = 0;
            self.durchlauf = 0;
            self.laeuft = true;
            // Ein neuer Lauf beendet jede Ruhe einer ausgeschalteten Bahn.
            self.ruhen.beende_alle();
        }
    }

    pub fn halte_an(&mut self) {
        self.laeuft = false;
        self.loese_alle_griffe();
        self.lauf_endet();
        let _ = self.reset_instanzstimmen();
    }

    /// Bereits gestartete Instanzstimmen muessen bis zu ihrem eigenen Note-Off oder
    /// Transportreset weiterklingen.
    pub(crate) fn halte_legacy_raster_an(&mut self) {
        self.laeuft = false;
    }

    pub fn laeuft(&self) -> bool {
        self.laeuft
    }

    pub fn setze_bpm(&mut self, bpm: f64) {
        if bpm.is_finite() {
            let vorher = self.bpm;
            self.bpm = bpm.clamp(MIN_BPM, MAX_BPM);
            for folge in &mut self.effektfolgen {
                folge.tempo(self.bpm);
            }
            // Taktdelay und Release des Duckers folgen dem Tempo.
            self.mix.tempo(self.bpm);
            // Laufende Geräteinstanzen mit Reglern im Takt (Styx, Lethe): nur bei einem anderen Tempo.
            if vorher != self.bpm {
                let takt = self.geraete_takt(0);
                self.instanzstimmen.setze_geraet_tempo(takt);
                for klang in &mut self.spur.klaenge {
                    if let Klangzustand::Geraet(g) = klang {
                        g.setze_tempo(takt);
                    }
                }
            }
        }
    }

    /// Das Tempo eines Musterfensters, am Frame seines Ereignisses. Der Takt springt dabei nicht: Bis hierher zählte er
    /// im alten Tempo, ab hier zählt er im neuen weiter. Dasselbe Tempo noch einmal ist nur ein Vergleich.
    #[inline]
    pub(crate) fn wende_tempo(&mut self, bpm: f64, frame: u64) {
        if bpm == self.bpm {
            return;
        }
        self.lauf_anker = (self.laufschlag(frame), frame);
        self.setze_bpm(bpm);
    }

    /// Tempo und Taktlage für die Gerätestimmen, `seit` Frames nach dem Anfang des Laufs. Echtzeit-fest.
    #[inline]
    fn geraete_takt(&self, seit: u64) -> geraete::Takt {
        geraete::Takt::neu(self.bpm, self.abtastrate, seit)
    }

    /// Wo der Lauf in diesem Block steht, einmal je Block aus der Zeitlinie: `anker` ist der Schlag am ersten Frame
    /// ihres Pakets, `frame` der Blockanfang. Ohne Anker (Planunterlauf) zählt der letzte weiter. Eine neue Epoche ist
    /// ein neuer Lauf.
    pub(crate) fn lage_der_zeitlinie(
        &mut self,
        epoche: u32,
        frame: u64,
        anker: Option<(f64, u64)>,
    ) {
        if self.lauf_epoche != epoche {
            self.lauf_epoche = epoche;
            self.lauf_anker = (0.0, frame);
            self.lauf_beginnt();
        }
        if let Some(anker) = anker {
            self.lauf_anker = anker;
        }
        self.tastenframe = frame.saturating_add(u64::from(self.blocklaenge));
        self.ohne_lauf = false;
        self.schlaglage(self.laufschlag(frame));
    }

    /// Eine Taste kommt ohne eigenen Frame. Ohne Lauf gibt es kein Raster. Echtzeit-fest.
    fn stelle_taste(&mut self) {
        self.ereignisframe = self.tastenframe;
        if self.ohne_lauf {
            self.lauf_anker = (0.0, self.tastenframe);
        }
    }

    /// Derselbe Anker für den Offline-Weg: Dort rechnet der kanonische Kanal die Effekte und bekommt seine Lage selbst
    /// (`StereoInstrumentMix::beginne_block`); hier lesen ihn nur die Geräte.
    pub(crate) fn verankere_lage(&mut self, schlag: f64, frame: u64) {
        self.lauf_anker = (schlag, frame);
    }

    /// Der Schlag im Lauf an einem Frame der Ereignisleitung.
    #[inline]
    fn laufschlag(&self, frame: u64) -> f64 {
        let (schlag, ab) = self.lauf_anker;
        let seit = if frame >= ab {
            (frame - ab) as f64
        } else {
            -((ab - frame) as f64)
        };
        schlag + seit * self.bpm / 60.0 / self.abtastrate
    }

    /// Der Frame im Lauf, an dem das gerade angewendete Ereignis steht: bei festem Tempo die Framezahl seit Schlag null,
    /// nach einem Tempowechsel dieselbe musikalische Stelle im neuen Tempo. Live und im Render dieselbe Zahl.
    #[inline]
    fn frame_im_lauf(&self) -> u64 {
        let frames = self.laufschlag(self.ereignisframe) * 60.0 * self.abtastrate / self.bpm;
        // Eine Umwandlung nach `u64` sättigt; negativ steht nur ein Block vor dem ersten Paket.
        frames.round() as u64
    }

    /// Dasselbe für das Raster mit sechzehn Schritten, wenn es selbst läuft. Einmal je Block nach
    /// [`Self::lage_der_zeitlinie`]: Hatte der Sequenzer danach keine Uhr, gilt sofort, was auf sie wartet.
    pub(crate) fn lage_des_rasters(&mut self) {
        if self.laeuft {
            self.schlaglage(self.sample as f64 * self.bpm / 60.0 / self.abtastrate);
        }
        if self.mix.stellung_ohne_uhr() {
            let klingt = !self.ruht();
            self.mix.stellung_gilt(klingt);
        }
    }

    fn schlaglage(&mut self, schlaege: f64) {
        for folge in &mut self.effektfolgen {
            folge.schlaglage(schlaege);
        }
        // Eine Stellung des Clubfilters, die auf den Takt wartet.
        if self
            .mix
            .stellung_faellig(schlaege, self.samples_pro_schritt() * 4.0)
        {
            let klingt = !self.ruht();
            self.mix.stellung_gilt(klingt);
        }
    }

    /// Zweimal Start ergibt zweimal denselben Lauf, auch bei frei laufenden Bewegungen.
    fn lauf_beginnt(&mut self) {
        for folge in &mut self.effektfolgen {
            folge.lauf_beginnt();
        }
        self.mix.stellung_mit_dem_lauf();
    }

    /// Stopp: Was sonst einen Akkord stehen liesse, dämpft ihn. Echtzeit-fest.
    pub(crate) fn lauf_endet(&mut self) {
        self.ohne_lauf = true;
        for folge in &mut self.effektfolgen {
            folge.lauf_endet();
        }
    }

    /// Ein Live-Wert in die gebaute Effektfolge einer Stimme. Eine ruhende Spur muss nicht geweckt werden: Ohne
    /// Eingang klingt der Wert nicht, und die Glätter gleiten beim nächsten Besuch weiter.
    #[inline]
    pub(crate) fn effektfolge_wert(
        &mut self,
        stimme: usize,
        revision: u64,
        index: u8,
        kennung: u8,
        wert: f32,
        gleiten: bool,
    ) {
        if let Some(folge) = self.effektfolgen.get_mut(stimme) {
            folge.live_wert(revision, index, kennung, wert, gleiten);
        }
    }

    pub(crate) fn setze_effektfolge(
        &mut self,
        stimme: usize,
        folge: Box<super::Effektfolge>,
    ) -> Option<Box<super::Effektfolge>> {
        if stimme >= self.spur.spuren() {
            return Some(folge);
        }
        // Angehalten ist nicht zwingend still: Klaviatur, Clips und alte
        // Klang-/Filterzustände können weiterklingen. Nur bei stillem Eingang darf die
        // Folge ohne Sample-Blende tauschen und quittieren.
        let input_silent = !self.laeuft
            && self.instanzstimmen.ruht()
            && self.spur.klaenge[stimme].ruht()
            && self.spur.clips[stimme].ruht()
            && self.spur.verklingend_rampe[stimme] <= 0.0
            && self.spur.zug[stimme].ruht();
        let Some(ziel) = self.effektfolgen.get_mut(stimme) else {
            return Some(folge);
        };
        self.ausklang_stimmen = self
            .ausklang_stimmen
            .max((stimme + 1).min(self.spur.spuren()));
        // `stimme < spuren() <= MAX_STIMMEN <= 64`: kein Schieben über die Wortbreite
        // (geprüft am Anfang und noch einmal durch `get_mut`).
        self.render_mask |= 1u64 << stimme;
        let alt = if input_silent {
            ziel.replace_silent(folge)
        } else {
            ziel.setze(folge)
        };
        // Eine laufende Fahrt führt auch die neue Folge vom ersten Frame an.
        self.fx_fahrten.je_ziel(|z, wert| {
            if usize::from(z.spur) == stimme {
                ziel.fahrt_wert(z.effekt, z.kennung, wert);
            }
        });
        alt
    }

    pub(crate) fn effektfolgen_abfall(&mut self) -> Option<Box<super::Effektfolge>> {
        for folge in &mut self.effektfolgen {
            if let Some(alt) = folge.abfall() {
                return Some(alt);
            }
        }
        None
    }

    /// Ob eine Folge dieses Sequenzers noch einen Kasten trägt, der als Abfall herauskommt.
    pub(crate) fn effektfolgen_warten(&self) -> bool {
        self.effektfolgen
            .iter()
            .any(super::effektfolge::KanalFolge::wartet)
    }

    /// Ob alle Stimmen-Effektfolgen ruhen.
    ///
    /// Echtzeit-Zone: liest nur, keine Allokation, keine Panik.
    pub(crate) fn effektfolgen_ruhen(&self) -> bool {
        self.effektfolgen
            .iter()
            .all(super::effektfolge::KanalFolge::ruht)
    }

    /// Speist jede nicht ruhende Stimmen-Effektfolge einen Frame lang mit Stille.
    ///
    /// Fuer einen Deck-Sequenzer hinter der Kanalzahl, den der Mixer sonst gar nicht
    /// betritt: So klingt eine Fahne aus, statt einzufrieren und nach dem
    /// Wiedervergroessern des Pults als Geisterfahne weiterzuspielen. Derselbe Weg wie
    /// bei den Folgen der Deckkanaele hinter der Kanalzahl.
    pub(crate) fn effektfolgen_mit_stille(&mut self) {
        for folge in &mut self.effektfolgen {
            if !folge.ruht() {
                let _ = folge.schritt(0.0, 0.0);
            }
        }
    }

    /// Denormals der Stimmen-Effektfolgen, einmal je Block - dieselbe Zeile wie in
    /// [`Self::saeubere`], fuer einen Sequenzer, dessen `saeubere` der Mixer nicht ruft.
    pub(crate) fn effektfolgen_saeubern(&mut self) {
        for folge in &mut self.effektfolgen {
            folge.saeubere();
        }
    }

    /// Nur Tests: ein Frame Signal direkt in die Folge einer Stimme.
    #[cfg(test)]
    pub(crate) fn effektfolge_anstossen(&mut self, stimme: usize, wert: f32) {
        let _ = self.effektfolgen[stimme].schritt(wert, wert);
    }

    pub fn bpm(&self) -> f64 {
        self.bpm
    }

    /// Setzt den Pegel einer Stimme als fertigen Faktor.
    ///
    /// Die Umrechnung aus Dezibel macht der Steuer-Pfad ([`stimme_faktor`]);
    /// hier wird nur ein Ziel gesetzt. Ein `powf` je Reglerzug gehört nicht in
    /// den Callback, und der Faktor null muss exakt null sein.
    #[inline]
    pub fn setze_stimme_gain(&mut self, stimme: Stimme, faktor: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        if faktor.is_finite() {
            let faktor = self.nimm_pegel_grund(stimme.index(), faktor);
            self.spur.stimme_gain[stimme.index()].setze_ziel(faktor);
        }
    }

    /// Merkt den Pegel einer Stimme ohne Bahn, geklemmt, und nimmt sie der Bahn weg. Callback-fest: vier
    /// Zuweisungen.
    #[inline]
    fn nimm_pegel_grund(&mut self, i: usize, faktor: f32) -> f32 {
        let faktor = faktor.clamp(0.0, 4.0);
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        self.render_mask |= bit;
        self.pegel_bahn &= !bit;
        self.pegel_wartet &= !bit;
        if let Some(grund) = self.pegel_grund.get_mut(i) {
            *grund = faktor;
        }
        faktor
    }

    /// Der Pegel aus einem Satz (Klangladen, Musterkante). Führt gerade eine Bahn die Stimme, merkt er sich nur und gilt
    /// ab ihrem Ende: Eine Tat an einem anderen Regler nähme der Bahn sonst mitten im Muster den Pegel weg. `sofort`
    /// ohne Rampe, für eine Stimme, die gerade schweigt.
    fn setze_stimme_gain_aus_satz(&mut self, stimme: Stimme, faktor: f32, sofort: bool) {
        if !self.gibt_es(stimme) || !faktor.is_finite() {
            return;
        }
        let i = stimme.index();
        if self.pegel_bahn & 1u64.checked_shl(i as u32).unwrap_or(0) != 0 {
            if let Some(grund) = self.pegel_grund.get_mut(i) {
                *grund = faktor.clamp(0.0, 4.0);
            }
        } else if sofort {
            self.setze_stimme_gain_sofort(stimme, faktor);
        } else {
            self.setze_stimme_gain(stimme, faktor);
        }
    }

    /// Führt den Glätter einer Stimme auf `ziel`; schweigt sie, sofort — ein Ton auf derselben Stelle begänne sonst im
    /// Pegel davor. Callback-fest.
    fn fuehre_pegel(&mut self, i: usize, ziel: f32) {
        let sofort = self.stimme_ruht(i) && !klang_gleitet_immer();
        if let Some(glaetter) = self.spur.stimme_gain.get_mut(i) {
            if sofort {
                glaetter.setze_sofort(ziel);
            } else {
                glaetter.setze_ziel(ziel);
            }
        }
    }

    /// Führte keine Bahn, geschieht nichts. Echtzeit-Zone: feste Felder, keine Allokation, kein
    /// Panikpfad.
    fn pegel_auf_grund(&mut self, i: usize) {
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        if self.pegel_bahn & bit == 0 {
            return;
        }
        self.pegel_bahn &= !bit;
        self.pegel_wartet &= !bit;
        if let Some(&grund) = self.pegel_grund.get(i) {
            self.fuehre_pegel(i, grund);
        }
    }

    /// Das Fenster einer Pegelbahn endet: Der Pegel der Spur gilt wieder, live wie im Render. Ruht die Bahn, führt die
    /// Hand schon. Echtzeit-Zone.
    pub(crate) fn gib_pegel_frei(&mut self, stimme: Stimme, herkunft: Herkunft) {
        if self
            .ruhen
            .verwirft(stimme.index() as u8, ruhe::PEGEL, herkunft)
        {
            return;
        }
        self.pegel_auf_grund(stimme.index());
    }

    /// Der Schleifenpunkt: Ein Ereignis genau auf dem Schleifenende sendet der Planer nie, also gibt er selbst jeden
    /// geführten Pegel frei. Der neue Umlauf beginnt damit wie der erste. Echtzeit-Zone: höchstens 64 Bits.
    fn gib_alle_pegel_frei(&mut self) {
        let mut m = self.pegel_bahn;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            self.pegel_auf_grund(i);
        }
    }

    /// Einmal je Block nach Stopp oder Sprung. Echtzeit-Zone: höchstens 64 Stimmen, und nur solange eine wartet.
    fn pegel_nach_der_stille(&mut self) {
        let mut m = self.pegel_wartet;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if self.stimme_ruht(i) {
                self.pegel_auf_grund(i);
            }
        }
    }

    /// Wie [`Self::setze_stimme_gain`], aber ohne Rampe: für den Satz eines Musters an einer Stimme, die gerade gar
    /// nicht klingt — Planstart aus dem Stand, eine Musterkante in der Pause. Sonst begänne ein Ton auf der Kante im
    /// Pegel davor. Callback-fest: ein Vergleich und zwei Zuweisungen.
    #[inline]
    fn setze_stimme_gain_sofort(&mut self, stimme: Stimme, faktor: f32) {
        if !self.gibt_es(stimme) || !faktor.is_finite() {
            return;
        }
        let faktor = self.nimm_pegel_grund(stimme.index(), faktor);
        self.spur.stimme_gain[stimme.index()].setze_sofort(faktor);
    }

    /// Klingt die Stimme `i` gerade gar nicht? Dieselbe Bedingung wie die Ruhe einer Spur in der Mischschleife
    /// (`quelle_ruht` und ihre Effektfolge), die Instanzen aus der Maske des letzten Frames. Echtzeit-fest:
    /// Vergleiche über feste Felder, `get` statt Index, kein Panikpfad.
    fn stimme_ruht(&self, i: usize) -> bool {
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        (self.instanzstimmen.ruht() || self.instanz_maske & bit == 0)
            && self.spur.klaenge.get(i).is_none_or(Klangzustand::ruht)
            && self.spur.clips.get(i).is_none_or(Clip::ruht)
            && self.spur.verklingend_rampe.get(i).is_none_or(|r| *r <= 0.0)
            && self.spur.zug.get(i).is_none_or(StimmenZug::ruht)
            && self
                .effektfolgen
                .get(i)
                .is_none_or(super::effektfolge::KanalFolge::ruht)
    }

    /// Der Pegel einer Stimme aus dem Ring (`SeqBefehl::StimmeGain`: `seqStimmeGain`, Palette, Wiederherstellen):
    /// wie [`Self::setze_stimme_gain`], und bis zur nächsten Tafel übergeht der Satz eines Musters diesen Pegel —
    /// sonst nähme eine Musterkante der Hand den Pegel mitten im Zug weg. Der Satz eines Musters
    /// ([`Self::setze_stimme_gain_aus_satz`]) und die Pegelbahnen setzen das Bit nicht. Callback-fest: ein Bit mehr.
    #[inline]
    pub fn setze_stimme_gain_hand(&mut self, stimme: Stimme, faktor: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        self.pegel_hand |= 1u64 << stimme.index();
        self.starte_hand_frist();
        self.setze_stimme_gain(stimme, faktor);
    }

    /// Callback-fest: eine Multiplikation, die Umwandlung sättigt.
    #[inline]
    fn starte_hand_frist(&mut self) {
        self.hand_frist = (self.abtastrate * HAND_FRIST_S).max(1.0) as u32;
    }

    /// Ein Frame der Frist der Hand: Läuft sie ab, halten losgelassene Regler und Pegel aus der Hand nicht länger
    /// gegen den Satz eines Musters. Ohne Frist ein Vergleich. Callback-fest.
    #[inline]
    fn zaehle_hand_frist(&mut self) {
        if self.hand_frist != 0 {
            self.hand_frist -= 1;
            if self.hand_frist == 0 {
                self.klang_nachlauf.fill(0);
                self.pegel_hand = 0;
            }
        }
    }

    /// Die Frist einer Ruhe in Frames ([`ruhe::FRIST_S`]). Callback-fest: eine Multiplikation, die Umwandlung sättigt.
    #[inline]
    fn ruhe_frist(&self) -> u64 {
        (self.abtastrate * ruhe::FRIST_S).max(1.0) as u64
    }

    /// Die Uhr der Ruhen um einen Block weiter, und die der Tasten: Der Mixer ruft sie je Block für jeden Sequenzer, auch
    /// wenn danach nichts gerechnet wird — sonst zählte die Frist in der Stille nicht. Zwei Additionen.
    #[inline]
    pub fn ruhe_uhr_vor(&mut self, frames: u32) {
        self.ruhen.vor(frames);
        self.blocklaenge = frames;
        self.tastenframe = self.tastenframe.saturating_add(u64::from(frames));
        if self.pegel_wartet != 0 {
            self.pegel_nach_der_stille();
        }
        if self.mix.clubfahrt_wartet() && self.ruht() {
            self.mix.clubfahrt_zum_grund(false);
        }
    }

    /// 0 ändert nichts. Ein Vergleich.
    #[inline]
    pub fn sieh_auftrag(&mut self, auftrag: u64) {
        self.ruhen.sieh_auftrag(auftrag);
    }

    /// Echtzeit: höchstens 64 Einträge.
    pub fn muster_fenster(&mut self, muster: u16, lage: u64) {
        self.ruhen.fenster(muster, lage);
    }

    /// Ruht die Pegelbahn dieser Stimme in irgendeinem Muster? Ein Bitvergleich.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn pegelbahn_ruht(&self, stimme: Stimme) -> bool {
        self.ruhen.ruht(stimme.index() as u8, ruhe::PEGEL)
    }

    /// Ein Punkt einer Pegelbahn aus dem Plan: Er setzt den Pegel der Stimme, ausser seine Bahn ruht, weil die Hand sie
    /// beim Loslassen ausgeschaltet hat — nur ihr Muster, nur dieser Plan —, oder die Hand hält den Pegel gerade. Die
    /// Ruhe wird zuerst gefragt (sie bindet ihr Fenster am ersten Punkt ihres Musters). Der Grundpegel bleibt
    /// gemerkt: Am Ende ihres Fensters gilt er wieder ([`Self::gib_pegel_frei`]).
    #[inline]
    pub fn setze_stimme_gain_aus_bahn(&mut self, stimme: Stimme, faktor: f32, herkunft: Herkunft) {
        if !self.gibt_es(stimme) || !faktor.is_finite() {
            return;
        }
        let i = stimme.index();
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        let ruht = self.ruhen.verwirft(i as u8, ruhe::PEGEL, herkunft);
        if ruht || self.pegel_griff & bit != 0 {
            return;
        }
        self.render_mask |= bit;
        self.pegel_bahn |= bit;
        self.pegel_wartet &= !bit;
        self.fuehre_pegel(i, faktor.clamp(0.0, 4.0));
    }

    /// Die Hand greift an den Pegel der Stimmen in `maske` oder lässt ihn los. Solange sie greift, übergehen
    /// [`Self::setze_stimme_gain_aus_bahn`] die Punkte der Pegelbahnen dieser Stimmen und [`Self::wende_klang_platz`]
    /// ihren Satzpegel: Der Pegel bleibt, wie die Hand ihn hält, auch wenn sie still steht. Lässt sie los, setzt der
    /// nächste Punkt der Bahn den Pegel wieder (eine Pegelbahn wirkt nur an ihren Punkten); schaltet die Tat die Bahn
    /// aus, ruht sie ([`Self::lasse_pegel_los_mit_fahrt_aus`]).
    pub fn setze_pegel_griff(&mut self, maske: u64, an: bool) {
        if !an {
            self.pegel_griff &= !maske;
            return;
        }
        let mut m = maske;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if self.gibt_es(Stimme::von_index(i)) {
                self.pegel_griff |= 1u64 << i;
            }
        }
    }

    /// Klingt das Muster `platz` (ab 1, 0 = nicht genannt) so, dass ein Wert der Hand jetzt in die Zeile gehört? Mit
    /// Klang je Muster gehört die Zeile dem klingenden Muster; ohne Tafel teilen alle Muster sie, und ohne genanntes
    /// Muster oder ohne bekannten Musterwechsel gilt der Wert wie bisher.
    #[inline]
    fn wert_gilt_fuer(&self, platz: u16) -> bool {
        platz == 0 || self.klang_tafel.is_none() || self.ruhen.klingt(platz) != Some(false)
    }

    /// Die Pegelbahn des Musters ruht, bis ein anderes Muster beginnt, ein neuer Plan läuft oder die Frist abläuft.
    /// Echtzeit: höchstens 64 Bits, je Bit höchstens 128 Vergleiche der Ruhen.
    pub fn lasse_pegel_los_mit_fahrt_aus(&mut self, maske: u64, faktor: f32, platz: u8) {
        let genannt = u16::from(platz);
        let gilt = self.wert_gilt_fuer(genannt);
        let muster = if genannt != 0 {
            Some(genannt)
        } else {
            self.ruhen.klingendes_muster()
        };
        let frist = self.ruhe_frist();
        let mut m = maske;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let stimme = Stimme::von_index(i);
            if !self.gibt_es(stimme) {
                continue;
            }
            if gilt {
                self.setze_stimme_gain_hand(stimme, faktor);
            }
            if let Some(muster) = muster {
                let im_fenster = self.ruhen.klingt(muster) == Some(true);
                self.ruhen
                    .setze(i as u8, ruhe::PEGEL, muster, im_fenster, frist);
            }
        }
    }

    /// Setzt den fertigen Faktor eines EQ-Bandes im Kanalzug einer Stimme.
    ///
    /// Die Kennlinie rechnet der Steuer-Pfad (`dsp::knopf_zu_gain` in
    /// `ws.rs`) -- dieselbe Aufteilung wie bei [`Self::setze_stimme_gain`]
    /// und wie am Deck.
    ///
    /// Callback-fest: eine Klemme und ein paar Vergleiche.
    #[inline]
    pub fn setze_stimme_eq(&mut self, stimme: Stimme, band: Band, faktor: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        self.render_mask |= 1u64 << stimme.index();
        self.spur.zug[stimme.index()].setze_band(band, faktor);
    }

    /// Stellt Filterregler und Guete im Kanalzug einer Stimme.
    #[inline]
    pub fn setze_stimme_filter(&mut self, stimme: Stimme, stellung: f32, guete: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        self.render_mask |= 1u64 << stimme.index();
        self.spur.zug[stimme.index()].stelle_filter(stellung, guete);
    }

    /// Waehlt die Filterart im Kanalzug einer Stimme.
    #[inline]
    pub fn setze_stimme_filter_art(&mut self, stimme: Stimme, art: Filterart) {
        if !self.gibt_es(stimme) {
            return;
        }
        self.render_mask |= 1u64 << stimme.index();
        self.spur.zug[stimme.index()].setze_filter_art(art);
    }

    /// Nur fuer Tests: ob der Zug einer Stimme gerade uebersprungen wird.
    #[cfg(test)]
    pub fn zug_umgangen(&self, stimme: Stimme) -> bool {
        if !self.gibt_es(stimme) {
            return true;
        }
        self.spur.zug[stimme.index()].umgangen()
    }

    /// Stellt das eine Effektpaar der Stimmen.
    ///
    /// Die Zeit kommt fertig in Sekunden, gerechnet aus Beats und dem Tempo des
    /// Sequenzers im Steuer-Pfad — nicht aus dem eines Decks: Der Sequenzer hat sein
    /// eigenes Tempo, und ein Echo im Sequenzer, das am Deck A hinge, wäre eine Zahl
    /// ohne Bezugsrahmen.
    ///
    /// Callback-fest: nur Zuweisungen und Klemmen.
    #[inline]
    pub fn setze_stimmen_fx(
        &mut self,
        typ: super::Effekttyp,
        zeit_s: f32,
        laenge: f32,
        daempfung: f32,
    ) {
        self.stimmenfx.setze(typ, zeit_s, laenge, daempfung);
    }

    /// Setzt den Send einer Stimme in das Effektpaar.
    #[inline]
    pub fn setze_stimme_send(&mut self, stimme: Stimme, send: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        self.render_mask |= 1u64 << stimme.index();
        self.stimmenfx.setze_send(stimme.index(), send);
    }

    /// Ein Befehl an den Mix: Tafelregler, Ducktiefe und -quelle, Send in Raum oder Delay,
    /// Summenkette. Eine Stimme, die es nicht gibt, wird verworfen; ein Send weckt ihr Bit in der
    /// Mischmaske, wie `setze_stimme_send`. Callback-fest: Zuweisungen, Klemmen, einmal `powf`/`exp`
    /// je Reglerwechsel.
    pub fn mix_befehl(&mut self, befehl: MixBefehl) {
        let stimme = match befehl {
            MixBefehl::DuckTiefe(stimme, _) | MixBefehl::DuckQuelle(stimme) => stimme,
            MixBefehl::Send(_, stimme, _)
            | MixBefehl::DuckLaenge(stimme, _)
            | MixBefehl::Pan(stimme, _)
            | MixBefehl::Breite(stimme, _)
            | MixBefehl::Weite(stimme, _)
            | MixBefehl::Zug(stimme, _)
            | MixBefehl::Tor(stimme, _)
            | MixBefehl::Fuehrt(stimme, _)
            | MixBefehl::Vorbei(stimme, _) => Some(stimme),
            MixBefehl::Regler(..)
            | MixBefehl::Clubgriff(..)
            | MixBefehl::StellungAb(..)
            | MixBefehl::SummeAktiv(_)
            | MixBefehl::SummeFassung(_)
            | MixBefehl::SummePreset(_)
            | MixBefehl::ReleaseFolgtTempo
            | MixBefehl::Grundstellung => None,
        };
        if let Some(stimme) = stimme {
            if !self.gibt_es(stimme) {
                return;
            }
            if matches!(befehl, MixBefehl::Send(..)) {
                self.render_mask |= 1u64 << stimme.index();
            }
        }
        // Den Pan hält das Stereobild, nicht der Mix.
        match befehl {
            MixBefehl::Pan(stimme, pan) => self.setze_stimme_pan(stimme, pan),
            MixBefehl::Breite(stimme, breite) => self.setze_stimme_breite(stimme, breite),
            MixBefehl::Weite(stimme, weite) => self.setze_stimme_weite(stimme, weite),
            // Zugpegel und Tor: an einer schweigenden Spur sofort — ein Render beginnt sonst mit einer stummen
            // Spur, die noch ausblendet —, sonst gerampt; die Spur bleibt wach, bis die Rampe steht.
            MixBefehl::Zug(stimme, _) | MixBefehl::Tor(stimme, _) => {
                let still = self.spur_schweigt(stimme.index());
                self.mix.zug(befehl, still);
                if !still {
                    self.render_mask |= 1u64 << stimme.index();
                }
            }
            MixBefehl::Vorbei(stimme, an) => {
                let still = self.spur_schweigt(stimme.index());
                self.mix.setze_vorbei(stimme.index(), an, still);
            }
            // Der Clubfilter wird in der Mitte nicht gerechnet und weiß darum nicht, ob etwas klingt. Klingt etwas,
            // fährt er los; sonst steht er sofort an seinem Ort, damit ein Lauf dort beginnt, live wie im Render.
            MixBefehl::Regler(MixBaustein::Clubfilter, ..) => {
                if !self.ruht() {
                    self.mix.wecke_clubfilter();
                }
                self.mix.befehl(befehl);
            }
            MixBefehl::Clubgriff(platz, wert, griff, fahrt_aus) => {
                self.clubgriff(platz, wert, griff, fahrt_aus);
            }
            _ => self.mix.befehl(befehl),
        }
    }

    /// Die Hand am Clubfilter: greift, zieht, lässt los. Echtzeit-Zone: höchstens 32 Vergleiche der Bank und 128
    /// der Ruhen.
    fn clubgriff(
        &mut self,
        platz: u8,
        wert: f32,
        griff: Option<bool>,
        fahrt_aus: crate::commands::FahrtAus,
    ) {
        let klingt = !self.ruht();
        if griff == Some(false) && fahrt_aus.an() {
            let fuehrt = self.mix.clubfahrt_muster(platz);
            let muster = match u16::from(fahrt_aus.platz()) {
                0 => fuehrt.or(self.ruhen.klingendes_muster()),
                genannt => Some(genannt),
            };
            if let Some(muster) = muster {
                if fuehrt == Some(muster) {
                    self.mix.nimm_clubfahrt(platz);
                }
                let im_fenster = self.ruhen.klingt(muster) == Some(true);
                let frist = self.ruhe_frist();
                self.ruhen
                    .setze(ruhe::CLUBFILTER, platz, muster, im_fenster, frist);
            }
        }
        let dauer = self.live_rampen.uebergabe_frames();
        self.mix.clubgriff(platz, wert, griff, klingt, dauer);
    }

    /// Ob eine Spur gerade nichts zu klingen hat: Klang, Clip, Ablösung, Kanalzug, Instanzen, Effektfolge und Weite ruhen.
    fn spur_schweigt(&self, i: usize) -> bool {
        self.spur.klaenge.get(i).is_none_or(Klangzustand::ruht)
            && self.spur.clips.get(i).is_none_or(Clip::ruht)
            && self.spur.verklingend_rampe.get(i).is_none_or(|r| *r <= 0.0)
            && self.spur.zug.get(i).is_none_or(StimmenZug::ruht)
            && self.instanz_maske & (1u64 << (i as u32 & 63)) == 0
            && self
                .effektfolgen
                .get(i)
                .is_none_or(super::effektfolge::KanalFolge::ruht)
            && !self.bild.klingt(i)
    }

    /// Die Messung der Mixerseite, einmal je Block: ob sie läuft.
    pub fn mixmessung_an(&mut self, an: bool) {
        self.mix.messung_an(an);
    }

    /// Liest die gehaltenen Spitzen der Spuren und Wege ab und lässt sie um `rest` zurückfallen.
    pub fn mixmessung_ablesen(&mut self, rest: f32, melde: impl FnMut(Messplatz, f32)) {
        self.mix.messung_ablesen(rest, melde);
    }

    /// Die Spuren, denen eine Live-Ansicht zusieht, ein Bit je Spur, einmal je Block.
    pub(super) fn live_spuren(&mut self, spuren: u64) {
        let mut anders = self.mix.live_spuren(spuren);
        while anders != 0 {
            let i = anders.trailing_zeros();
            anders &= anders - 1;
            if let Some(folge) = self.effektfolgen.get_mut(i as usize) {
                folge.horche((spuren >> i) & 1 != 0);
            }
        }
    }

    /// Ob eine Live-Ansicht die Musik ohne die Kick zeigt, einmal je Block, und ihr Wert im eben gerechneten Frame.
    pub(super) fn live_ohne_kick(&mut self, an: bool) {
        self.mix.live_ohne_kick(an);
    }

    #[inline]
    pub(super) fn live_wert_ohne_kick(&mut self) -> (f32, f32) {
        self.mix.live_wert_ohne_kick()
    }

    #[cfg(test)]
    pub(super) fn live_ohne_kick_fuer_test(&self) -> bool {
        self.mix.live_ohne_kick_fuer_test()
    }

    #[cfg(test)]
    pub(super) fn live_spuren_fuer_test(&self) -> u64 {
        self.mix.live_spuren_fuer_test()
    }

    #[inline]
    pub(super) fn live_wert(&mut self, spur: usize) -> (f32, f32) {
        self.mix.live_wert(spur)
    }

    /// Was das Gerät einer Spur gerade rechnet: die Werte ihrer zuletzt angeschlagenen klingenden Stimme, dazu ihre
    /// Anschläge. Einmal je Block, nur für angesehene Spuren.
    pub(super) fn innen(&self, spur: usize) -> Innen {
        let (anschlaege, raster_ab) = self.anschlaege.get(spur).copied().unwrap_or_default();
        let Some(clip) = self.spur.clips.get(spur) else {
            return Innen::NICHTS;
        };
        let (innen, frames) = match (
            self.instanzstimmen.innen(spur, clip),
            self.spur.klaenge.get(spur),
        ) {
            (Some((innen, alter)), _) => (innen, u64::from(alter)),
            // Das alte Raster schlägt den Klang der Spur selbst an; dort zählt die Uhr des Sequenzers.
            (None, Some(klang)) if !klang.ruht() => {
                let leitung = self.spur.leitungen.get(spur).map_or(&[][..], |l| &l[..]);
                (
                    klang.innen(leitung, clip),
                    self.sample.saturating_sub(raster_ab),
                )
            }
            _ => {
                return Innen {
                    anschlaege,
                    ..Innen::NICHTS
                };
            }
        };
        Innen {
            anschlaege,
            seit_s: (frames as f64 / self.abtastrate) as f32,
            ..innen
        }
    }

    /// Wie [`Self::innen`]: einmal je Block, nur für angesehene Spuren.
    pub(super) fn kette(&mut self, spur: usize) -> super::effektfolge::Kette {
        self.effektfolgen.get_mut(spur).map_or(
            super::effektfolge::Kette::KEINE,
            super::effektfolge::KanalFolge::lies_kette,
        )
    }

    /// Nur fuer Tests: ob das Effektpaar gerade uebersprungen wird.
    #[cfg(test)]
    pub fn stimmenfx_umgangen(&self) -> bool {
        self.stimmenfx.umgangen()
    }

    /// Stellt den Pan einer Stimme, −1 (links) … 0 (Mitte) … +1 (rechts).
    ///
    /// Das Gesetz ist [`crate::schnitt::pan_gains`] — dasselbe, das der Arrangementkanal und der Projekt-Render
    /// rechnen.
    #[inline]
    pub fn setze_stimme_pan(&mut self, stimme: Stimme, pan: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        let i = stimme.index();
        let sofort = i >= self.ausklang_stimmen;
        self.bild.setze_pan(i, pan, sofort);
        if !sofort {
            self.render_mask |= 1u64 << i;
        }
    }

    /// Stellt die Breite einer Stimme, 0 (mono) … 1 (unberührt) … `stereobild::BREITE_MAX` = 2.
    #[inline]
    pub fn setze_stimme_breite(&mut self, stimme: Stimme, breite: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        let i = stimme.index();
        let sofort = i >= self.ausklang_stimmen;
        self.bild.setze_breite(i, breite, sofort);
        if !sofort {
            self.render_mask |= 1u64 << i;
        }
    }

    /// Stellt die Weite einer Stimme, 0 (aus) … 1: Ein Klang, der auf beiden Seiten dasselbe spielt, bekommt eine
    /// Seite; links plus rechts bleibt gleich.
    ///
    /// Callback-fest.
    #[inline]
    pub fn setze_stimme_weite(&mut self, stimme: Stimme, weite: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        let i = stimme.index();
        let mitlaufend = i < self.ausklang_stimmen;
        let sofort = !mitlaufend || self.spur_schweigt(i);
        self.bild.setze_weite(i, weite, sofort);
        if mitlaufend {
            self.render_mask |= 1u64 << i;
        }
    }

    /// Schiebt den Lauf so, dass er an der gewünschten Stelle im Schlag steht.
    ///
    /// `ziel` läuft von 0 (genau auf dem Schlag) bis unter 1 (kurz davor).
    ///
    /// Warum das reicht und keine Regelschleife nötig ist: Der Sequenzer zählt
    /// Geräte-Samples, und das Deck tut es auch — beide hängen an derselben Uhr.
    #[must_use = "der verdraengte Puffer darf im Callback nicht fallen gelassen werden"]
    #[inline]
    pub fn setze_clip(
        &mut self,
        stimme: Stimme,
        puffer: Option<crate::decode::GeteilterTrack>,
    ) -> Option<crate::decode::GeteilterTrack> {
        // Gibt es die Spur nicht, kommt der Puffer unveraendert zurueck - der Steuer-Pfad
        // laesst ihn dann fallen, nicht der Callback.
        if !self.gibt_es(stimme) {
            return puffer;
        }
        let i = stimme.index();
        // Vor dem Eigentuemertausch werden nur die kleinen Copy-Zustaende der Lese-Cursor
        // verworfen; der alte Arc geht anschliessend an den Steuerpfad zurueck.
        self.instanzstimmen.verwerfe_samples(i);
        let alt = self.spur.clips[i].setze(puffer, self.abtastrate);
        self.live_budget.record_legacy_trigger(
            i,
            !self.spur.klaenge[i].ruht() || !self.spur.clips[i].ruht(),
            false,
        );
        alt
    }

    /// Stimmt den Clip einer Stimme, in Halbtönen.
    ///
    /// Ein Sampler, kein Zeitdehner: Gelesen wird um `2^(n/12)` schneller oder
    /// langsamer — +12 klingt eine Oktave höher und ist halb so lang. Gebrochene Werte
    /// sind Cent.
    #[inline]
    pub fn setze_clip_tonhoehe(&mut self, stimme: Stimme, halbtoene: f32) {
        if self.gibt_es(stimme) {
            self.spur.clips[stimme.index()].setze_stimmung(clip_tonfaktor(halbtoene));
        }
    }

    /// Das Frequenzverhältnis, mit dem der Clip einer Stimme gestimmt ist; 1,0 ist die
    /// Originallage.
    ///
    /// `#[cfg(test)]`: Im Betrieb liest niemand die Zahl aus dem Callback zurück — der
    /// Statusbericht nennt sie aus dem Spiegel der Mischung, der sie gestellt hat.
    #[cfg(test)]
    pub fn clip_tonfaktor_von(&self, stimme: Stimme) -> f64 {
        if self.gibt_es(stimme) {
            self.spur.clips[stimme.index()].stimmung()
        } else {
            1.0
        }
    }

    /// Welche Stimmen einen Clip tragen — als Bitmaske, Bit `stimme.index()`.
    ///
    /// Eine Maske und keine vier Wahrheitswerte: Sie geht als ein `u64` in die
    /// Telemetrie; der Server teilt sie in zwei u32.
    pub fn clip_maske(&self) -> u64 {
        const _: () = assert!(
            MAX_STIMMEN <= 64,
            "MAX_STIMMEN passt nicht mehr in die 64 Bit der Clip-Maske"
        );
        let mut m = 0;
        // Über alle Plätze, nicht nur die aktiven: Wer eine Stimme wegnimmt
        // und wiederholt, findet seinen Clip wieder — und die Oberfläche
        // soll das auch anzeigen können.
        for i in 0..self.spur.spuren().min(MAX_STIMMEN) {
            if self.spur.clips[i].belegt() {
                m |= 1 << i;
            }
        }
        m
    }

    pub fn phase_setzen(&mut self, ziel: f32) {
        let schritt = self.samples_pro_schritt();
        if !schritt.is_finite() || schritt <= 0.0 {
            return;
        }
        // Ein Schlag sind vier Schritte: Schritte = 16 Sechzehntel auf
        // BEATS_PRO_TAKT = 4 Schläge.
        let schlag = schritt * 4.0;
        let ziel = f64::from(ziel.clamp(0.0, 0.999_999));

        let jetzt = (self.sample as f64) % schlag;
        let soll = ziel * schlag;
        // Immer vorwärts schieben, nie zurück: Ein Rückwärtssprung liesse
        // denselben Schritt zweimal auslösen — man hörte einen Doppelschlag.
        let delta = ((soll - jetzt) % schlag + schlag) % schlag;
        self.sample = self.sample.saturating_add(delta as u64);
        // Der Merker muss mit: Sonst gilt der eben übersprungene Schritt als
        // schon ausgelöst, und der nächste fällt aus.
        self.letzter_schritt = None;
        // Und der wartende Schritt ebenfalls: Sein `geplant_ab` zeigt auf eine Stelle, die
        // der Sprung gerade hinter sich gelassen hat.
        self.geplanter_schritt = None;
        self.geplant_ab = 0;
        // Dasselbe gilt für die Ratschen dieses Schritts: Ihr Nullpunkt liegt hinter dem
        // Sprung, und der nächste Schritt plant sie ohnehin neu.
        self.ratsche_naechst = u64::MAX;
        self.spur.ratsche_rest.fill(0);
    }

    /// Wo der Lauf gerade im Schlag steht, 0 bis unter 1.
    ///
    /// `#[cfg(test)]`, weil sie nur von Tests gebraucht wird: Der Callback rechnet die
    /// Phase selbst.
    #[cfg(test)]
    pub fn phase(&self) -> f32 {
        let schritt = self.samples_pro_schritt();
        if !schritt.is_finite() || schritt <= 0.0 {
            return 0.0;
        }
        let schlag = schritt * 4.0;
        (((self.sample as f64) % schlag) / schlag) as f32
    }

    /// Gibt es diese Spur überhaupt?
    ///
    /// Echtzeit-Zone.
    #[inline]
    fn gibt_es(&self, stimme: Stimme) -> bool {
        stimme.index() < self.spur.spuren()
    }

    /// Schaltet einen Schritt einer Stimme im bearbeiteten Platz.
    pub fn setze_schritt(&mut self, stimme: Stimme, schritt: usize, an: bool) {
        if !self.gibt_es(stimme) {
            return;
        }
        if schritt < SCHRITTE {
            let reihe = &mut self.spur.muster[self.bearbeitet][stimme.index()];
            reihe[schritt] = an;
            // Das Belegungswort mitführen: sechzehn Vergleiche je Befehl statt 8192 je Block.
            // `stimme.index() < spuren() <= 64`.
            let traegt = reihe.iter().any(|x| *x);
            let bit = 1u64 << stimme.index();
            let wort = &mut self.spur.belegt_worte[self.bearbeitet];
            *wort = if traegt { *wort | bit } else { *wort & !bit };
        }
    }

    /// Wählt den Platz, den `setze_schritt` und `leere` bearbeiten.
    ///
    /// Ändert nicht, was gerade klingt — man baut das nächste Muster,
    /// während das aktuelle läuft.
    pub fn waehle_platz(&mut self, slot: usize) {
        if slot < SLOTS {
            self.bearbeitet = slot;
        }
    }

    pub fn bearbeiteter_platz(&self) -> usize {
        self.bearbeitet
    }

    /// Setzt ein Kettenglied: welcher Platz, wie oft.
    ///
    /// `wiederholungen == 0` überspringt das Glied, ohne die Kette umzubauen.
    pub fn setze_kettenglied(&mut self, index: usize, slot: u8, wiederholungen: u8) {
        if index < KETTE_MAX && (slot as usize) < SLOTS {
            self.kette[index] = (slot, wiederholungen);
        }
    }

    /// 0 schaltet die Kette ab — dann läuft der bearbeitete Platz in Schleife.
    pub fn setze_ketten_laenge(&mut self, laenge: usize) {
        self.ketten_laenge = laenge.min(KETTE_MAX);
        if self.glied >= self.ketten_laenge {
            self.glied = 0;
            self.durchlauf = 0;
        }
    }

    /// Welcher Platz gerade klingt.
    ///
    /// Ohne Kette ist das der bearbeitete; mit Kette der des aktuellen
    /// Glieds. Ein Glied mit 0 Wiederholungen wird übersprungen.
    #[inline]
    pub fn klingender_platz(&self) -> usize {
        if self.ketten_laenge == 0 {
            return self.bearbeitet;
        }
        let (slot, _) = self.kette[self.glied.min(KETTE_MAX - 1)];
        (slot as usize).min(SLOTS - 1)
    }

    /// Welche der vier gebauten Stimmen in welchem Muster-Platz ueberhaupt vorkommt —
    /// als 32 Bit.
    ///
    /// Bit `platz * STIMMEN + stimme` ist gesetzt, wenn dieses Muster fuer
    /// diese Stimme mindestens einen Schritt traegt.
    pub fn belegung(&self) -> u32 {
        const _: () = assert!(
            SLOTS * STIMMEN <= 32,
            "SLOTS * STIMMEN passt nicht mehr in die 32 Bit der Belegung"
        );
        // Aus den gepflegten Wörtern: je Platz die vier untersten Bits.
        let mut bits = 0u32;
        for (platz, wort) in self.spur.belegt_worte.iter().enumerate() {
            bits |= ((*wort & 0b1111) as u32) << (platz * STIMMEN);
        }
        bits
    }

    /// Dieselbe Auskunft für alle [`MAX_STIMMEN`] — ein Wort je Platz.
    ///
    /// Bit `stimme` im Wort `platz` ist gesetzt, wenn dieses Muster für
    /// diese Stimme mindestens einen Schritt trägt.
    ///
    /// Intern acht u64; der Steuerpfad teilt jedes Wort in zwei exakte u32-Felder für
    /// JSON/JavaScript.
    pub fn belegung_plaetze(&self) -> [u64; SLOTS] {
        const _: () = assert!(
            MAX_STIMMEN <= 64,
            "MAX_STIMMEN passt nicht mehr in die 64 Bit eines Platzworts"
        );
        self.spur.belegt_worte
    }

    #[cfg(test)]
    fn belegung_plaetze_gerechnet(&self) -> [u64; SLOTS] {
        let mut worte = [0u64; SLOTS];
        for (platz, wort) in worte.iter_mut().enumerate() {
            for stimme in 0..self.spur.spuren().min(MAX_STIMMEN) {
                if self.spur.muster[platz][stimme].iter().any(|an| *an) {
                    *wort |= 1 << stimme;
                }
            }
        }
        worte
    }

    pub fn ketten_laenge(&self) -> usize {
        self.ketten_laenge
    }

    /// Welches Kettenglied gerade läuft, und die wievielte Wiederholung.
    pub fn kettenstand(&self) -> (usize, u8) {
        (self.glied, self.durchlauf)
    }

    /// Schaltet die Kette ein Glied weiter. Nur am Taktende aufzurufen.
    ///
    /// Warum das hier steht und nicht in einem Zeitgeber im Steuer-Pfad: Ein
    /// Timer-Thread, der Muster umschaltet, eiert hörbar — er trifft den Taktwechsel
    /// nie genau, weil er einer anderen Uhr folgt als der Callback.
    #[inline]
    fn kette_weiter(&mut self) {
        if self.ketten_laenge == 0 {
            return;
        }
        self.durchlauf = self.durchlauf.saturating_add(1);

        // Glieder mit 0 Wiederholungen sind uebersprungen. Die Schleife hoert nach
        // KETTE_MAX Versuchen auf - sonst dreht sie sich ewig, wenn alle Glieder auf 0
        // stehen.
        for _ in 0..KETTE_MAX {
            let (_, wdh) = self.kette[self.glied.min(KETTE_MAX - 1)];
            if self.durchlauf < wdh {
                return;
            }
            self.glied = (self.glied + 1) % self.ketten_laenge.max(1);
            self.durchlauf = 0;
            let (_, naechste_wdh) = self.kette[self.glied.min(KETTE_MAX - 1)];
            if naechste_wdh > 0 {
                return;
            }
        }
    }

    /// Nur in Tests: die Oberfläche liest das ganze Muster aus dem Bericht.
    #[cfg(test)]
    pub fn schritt(&self, stimme: Stimme, schritt: usize) -> bool {
        if !self.gibt_es(stimme) {
            return false;
        }
        schritt < SCHRITTE && self.spur.muster[self.bearbeitet][stimme.index()][schritt]
    }

    /// Das ganze Muster einer Stimme.
    /// Wird über den Statusbericht aus `AppState` geliefert, nicht von hier.
    #[cfg(test)]
    pub fn muster(&self, stimme: Stimme) -> [bool; SCHRITTE] {
        if !self.gibt_es(stimme) {
            return [false; SCHRITTE];
        }
        self.spur.muster[self.bearbeitet][stimme.index()]
    }

    /// Löscht alle Schritte eines genannten Platzes.
    ///
    /// Nur die Schritte — nicht Tonhöhe, Notenlänge, Anschlagstärke, Ratsche oder
    /// Rampe.
    pub fn leere_platz(&mut self, slot: usize) {
        if slot < SLOTS {
            self.spur.muster[slot].fill([false; SCHRITTE]);
            self.spur.belegt_worte[slot] = 0;
        }
    }

    /// Kopiert einen Muster-Platz auf einen anderen.
    ///
    /// Sechs Felder und nicht nur die Kästchen. Tonhöhe, Notenlänge, Anschlagstärke,
    /// Ratsche und Rampe gehören zum Muster — eine Kopie, die nur die Schritte
    /// mitnimmt, wäre ein anderes Muster mit demselben Raster.
    pub fn kopiere_platz(&mut self, von: usize, nach: usize) {
        if von >= SLOTS || nach >= SLOTS || von == nach {
            return;
        }
        kopiere_reihe(&mut self.spur.muster, von, nach);
        // Beide Reihen stammen aus demselben Speicher und sind gleich lang: Die Kopie
        // trägt genau die Belegung der Quelle.
        self.spur.belegt_worte[nach] = self.spur.belegt_worte[von];
        kopiere_reihe(&mut self.spur.noten, von, nach);
        self.gates[nach] = self.gates[von];
        kopiere_reihe(&mut self.spur.velocity, von, nach);
        kopiere_reihe(&mut self.spur.ratchet, von, nach);
        self.automation[nach] = self.automation[von];
    }

    /// Der Schritt, der gerade klingt — für die Laufanzeige.
    pub fn aktueller_schritt(&self) -> usize {
        if !self.laeuft {
            return 0;
        }
        (self.schrittindex(self.sample) % SCHRITTE as u64) as usize
    }

    /// Steht still, solange er nicht läuft: `sample` wird nur in der
    /// Rechenschleife hochgezählt und beim Start auf 0 gesetzt. Der
    /// Steuer-Pfad rechnet daraus den nächstliegenden Schritt.
    pub fn sample(&self) -> u64 {
        self.sample
    }

    pub fn taktlage(&self) -> Option<(f64, f64)> {
        let schlag = self.samples_pro_schritt() * 4.0;
        (self.laeuft && schlag > 0.0).then(|| (self.sample as f64 / schlag, schlag))
    }

    /// Samples je Sechzehntel, in `f64`.
    #[inline]
    fn samples_pro_schritt(&self) -> f64 {
        // Ein Beat sind vier Sechzehntel.
        60.0 * self.abtastrate / (self.bpm * 4.0)
    }

    /// Der Schrittindex zu einem Sample-Zeitpunkt — absolut gerechnet.
    #[inline]
    fn schrittindex(&self, sample: u64) -> u64 {
        let laenge = self.samples_pro_schritt();
        if laenge <= 0.0 {
            return 0;
        }
        (sample as f64 / laenge) as u64
    }

    /// Zieht den Versatz eines Schritts — einmal, wenn er ansteht.
    ///
    /// Der Rasterplatz bleibt die absolute Herleitung aus dem Kopf der Datei
    /// (`index · L`); dazu kommt ein Versatz innerhalb des Schritts:
    ///
    /// ```text
    /// faellig, wenn sample >= index * L + versatz(index),   0 <= versatz < L
    /// ```
    ///
    /// Swing verschiebt jedes ungerade Sechzehntel um `L · (2s − 1)`; Humanize legt
    /// eine Ziehung aus 0…`humanize_frames` obendrauf.
    #[inline]
    fn plane_schritt(&mut self, index: u64) {
        self.geplanter_schritt = Some(index);
        let laenge = self.samples_pro_schritt();
        if !laenge.is_finite() || laenge <= 0.0 {
            self.geplant_ab = 0;
            self.geplante_staerke = 1.0;
            return;
        }
        // Swing: nur die ungeraden Sechzehntel, und nur nach hinten.
        let mut versatz = if index % 2 == 1 {
            laenge * f64::from(self.swing)
        } else {
            0.0
        };
        if self.humanize_frames > 0.0 {
            versatz += f64::from(self.humanize_frames * self.wuerfel());
        }
        self.geplante_staerke = if self.humanize_velocity > 0.0 {
            // Symmetrisch um 1,0: Der Anschlag darf leiser und lauter werden. Nur die Zeit ist
            // einseitig — eine lautere Note kostet keine Latenz.
            1.0 + self.humanize_velocity * (2.0 * self.wuerfel() - 1.0)
        } else {
            1.0
        };
        let deckel = (laenge - 1.0).max(0.0);
        self.geplant_ab = (index as f64 * laenge + versatz.clamp(0.0, deckel)) as u64;
    }

    /// Schlägt eine Stimme an — der einzige Ort, an dem das geschieht.
    ///
    /// Ratchets brauchen ihn ein zweites Mal.
    ///
    /// Callback-fest: ein `powf` je Auslöser und Stimme, keine Allokation, kein
    /// Schloss, keine unbegrenzte Schleife.
    #[inline]
    fn loese_aus(&mut self, stimme: Stimme, platz: usize, pos: usize, humanize: f32) {
        let i = stimme.index();

        // Die Anschlagstärke als Faktor: 127 ist voll, 64 die Hälfte.
        // Geteilt wird durch 127 und nicht durch 128, damit der Höchstwert
        // wirklich 1,0 ergibt.
        let staerke = (f32::from(self.spur.velocity[platz][i][pos]) / 127.0 * humanize)
            .clamp(1.0 / 127.0, 1.0);
        let note = self.spur.noten[platz][i][pos];

        // Die Laenge wird nur fuer Klaenge MIT Tonhoehe gerechnet: Ein Geraeusch sieht sie
        // ohnehin nicht an, und `samples_pro_schritt` ist eine Division. Liegt ein Clip
        // auf, klingt er statt des gebauten Klangs, und `laenge` waere eine Division je
        // Ausloeser umsonst.
        let laenge = if !self.clip_klingt(i) && self.spur.klaenge[i].hat_tonhoehe() {
            // Die Laenge in Samples: Sechzehntel mal Schrittdauer. Gerechnet
            // wird sie hier und nicht im Klang, weil nur der Sequenzer das
            // Tempo kennt — und weil sie sich mit jedem Tempowechsel aendert,
            // ohne dass jemand etwas umstellt.
            let gate = f64::from(self.gates[platz][pos]);
            (gate * self.samples_pro_schritt()) as u32
        } else {
            0
        };
        self.schlage_an(stimme, note, staerke, laenge);
    }

    /// Ob auf Spur `i` der Clip selbst klingt, statt des gebauten Klangs. Trägt er Schnipselgut und spielt die Spur
    /// Kokytos, ist er dessen Material; ein eingefrorener Klang trägt keines und klingt wie immer.
    #[inline]
    fn clip_klingt(&self, i: usize) -> bool {
        self.spur.clips[i].belegt()
            && !(self.spur.klang_vorlagen[i].liest_material() && self.spur.clips[i].gut().is_some())
    }

    /// Der gemeinsame Rumpf von Raster und Klaviatur.
    ///
    /// Ein Rumpf, zwei Wege hinein. Der Unterschied zwischen einem Schritt und
    /// einer Taste ist allein, woher Note, Stärke und Länge kommen — aus dem Muster
    /// oder aus dem Finger.
    #[inline]
    fn schlage_an(&mut self, stimme: Stimme, note: u8, staerke: f32, laenge: u32) {
        let i = stimme.index();
        // Ein Anschlag wird immer angenommen. Ob die Summe aller Sequenzer danach die Grenze überschreitet, fragt
        // der Mixer am Ende des Frames — und erst dann gibt der Sequenzer mit den meisten Stimmen seine
        // unwichtigsten ab.
        self.render_mask |= 1u64 << i;
        // Der Ducker: Ist das die Schlüsselspur, startet die Kurve — vor der Mischschleife dieses
        // Frames, wie die Klangauslösung.
        self.melde_anschlag(i, (staerke * 127.0).round() as u8, false);

        // Choke zuerst, dann der eigene Anschlag: Wer erst anschlüge und dann chokte,
        // schnitte sich selbst ab, sobald zwei Stimmen derselben Gruppe im selben Schritt
        // liegen.
        //
        // Höchstens `MAX_STIMMEN` Vergleiche je Auslöser, nicht je Frame — gezählt wird
        // bis `aktive_stimmen`.
        let gruppe = self.spur.choke_gruppe[i];
        if gruppe != 0 {
            let takt = self.choke_pro_frame;
            for anderer in 0..self.aktive_stimmen {
                if anderer != i && self.spur.choke_gruppe[anderer] == gruppe {
                    self.spur.clips[anderer].choke(takt);
                }
            }
        }

        // Liegt ein Clip auf, klingt er statt der gebauten Stimme. Der gebaute Kick, Snare
        // und HiHat haben keine Tonhöhe — sie sind Geräusche —, ihr Clip dagegen wird
        // transponiert wie der des Basses.
        if self.clip_klingt(i) {
            // Der Tonfaktor: das Frequenzverhältnis zur Basisnote. Eine Oktave höher heisst
            // doppelt so schnell gelesen — und damit halb so lang.
            let ton = (2.0_f64).powf((f64::from(note) - f64::from(BASIS_NOTE)) / 12.0);
            self.spur.clips[i].anschlag(staerke, ton);
            self.live_budget
                .record_legacy_trigger(i, !self.spur.clips[i].ruht(), true);
            return;
        }
        // Der Klang der Spur entscheidet, nicht ihre Nummer.
        //
        // Die Leitung dieser Spur geht mit.
        if let Klangzustand::Geraet(g) = self.spur.klaenge[i] {
            let saat = self.naechste_geraet_saat(i);
            let werte = self.geraet_werte_fuer(i, g.stimme());
            let velocity = (staerke.clamp(0.0, 1.0) * 127.0).round() as u8;
            // Im alten Raster zählt die eigene Uhr des Sequenzers als absoluter Frame.
            let metall = geraete::Metallquelle {
                frame: self.sample,
                takt: self.geraete_takt(self.sample),
                tabellen: Some(self.metall),
                thanatos: Some(self.thanatos),
            };
            // Makaria beginnt jede Note als neue Instanz, und im Raster ist die Spur einstimmig. Klingt die Vornote noch,
            // klingt sie über die Choke-Rampe aus wie bei einem Klangwechsel (`setze_klang`), statt im selben Frame von
            // ihrem Pegel auf null zu springen.
            if g.loest_ab() {
                self.loese_ab(i, g.stimme().merkmale().leitung);
            }
            if let Klangzustand::Geraet(z) = &mut self.spur.klaenge[i] {
                z.anschlag(note, velocity, &werte, saat, metall);
            }
            self.gib_stufe_werte(i, &werte);
            // Charon und Lethe halten ihr Gate, bis die Note endet; das Raster gibt ihnen kein Note-Off. Ein
            // Folgeschritt vor ihrem Ende schlägt in die klingende Instanz an und stellt die Zahl neu.
            self.geraet_gate_rest[i] = if g.stimme().hat_tonhoehe() {
                laenge.max(1)
            } else {
                0
            };
            self.live_budget
                .record_legacy_trigger(i, !self.spur.klaenge[i].ruht(), true);
            return;
        }
        let (klang, leitung) = (&mut self.spur.klaenge[i], &mut self.spur.leitungen[i]);
        klang.anschlag(note, laenge, staerke, leitung);
        self.live_budget
            .record_legacy_trigger(i, !klang.ruht(), true);
    }

    /// Der klingende Klang der Rasterspur `i` weicht einem neuen, ohne Sprung.
    ///
    /// Gewöhnlich rechnet er unter der Choke-Rampe weiter. Trägt der alte oder der neue seinen Zustand in der
    /// Leitung der Spur, geht das nicht: Dann klingt sein letzter Wert aus.
    fn loese_ab(&mut self, i: usize, leitung: bool) {
        if leitung {
            let (links, rechts) = self.spur.letzter[i];
            if links.abs().max(rechts.abs()) >= livebudget::HALTWERT_MIN {
                self.instanzstimmen.store_live_tail(i, links, rechts);
            }
            self.spur.verklingend[i] = Klangzustand::Stumm;
            self.spur.verklingend_rampe[i] = 0.0;
        } else {
            self.spur.verklingend[i] = self.spur.klaenge[i];
            self.spur.verklingend_rampe[i] = 1.0;
        }
        // Der neue Ton beginnt bei null; der alte Wert ist vergeben.
        self.spur.letzter[i] = (0.0, 0.0);
    }

    /// Gibt der Stufe hinter der Spur die Reglerzeile, die auch die Töne bekommen. Ohne Stufe ein Test.
    #[inline]
    fn gib_stufe_werte(&mut self, i: usize, werte: &[f32; geraete::GERAET_PARAM_MAX]) {
        if self.stufen_maske & (1u64 << (i & 63)) != 0
            && let Some(stufe) = self.spur.stufen.get_mut(i)
        {
            stufe.setze_werte(werte);
        }
    }

    /// Der letzte Wert der Spur vor ihrer Stufe: gebauter Klang und Instanzen (der Clip hat seine eigene Rampe).
    fn wert_vor_der_stufe(&self, i: usize) -> (f32, f32) {
        let (mut links, mut rechts) = self.spur.letzter.get(i).copied().unwrap_or((0.0, 0.0));
        if !self.instanzstimmen.ruht() && self.instanz_maske & (1u64 << (i & 63)) != 0 {
            links += self.instanz_summen.get(i).copied().unwrap_or(0.0);
            rechts += self.instanz_summen_r.get(i).copied().unwrap_or(0.0);
        }
        (links, rechts)
    }

    /// Stellt die Stufe hinter der Spur auf die Klangart ein. Wechselt sie, endet alles, was die Spur gerade spielt:
    /// Töne einer Klangart mit Stufe klängen ohne sie roh weiter und fremde Töne durch eine Stufe, für die sie nicht
    /// gebaut sind. Hörbar bleibt der letzte Wert der Spur, weich über acht Millisekunden
    /// ([`geraete::spurstufe::Spurstufe::belege`]).
    fn stelle_stufe(&mut self, i: usize, art: geraete::spurstufe::SpurstufenArt) {
        let bit = 1u64 << (i & 63);
        if self.stufen_maske & bit == 0 && art == geraete::spurstufe::SpurstufenArt::Keine {
            return;
        }
        let davor = self.wert_vor_der_stufe(i);
        let zeile = self
            .geraet_werte
            .get(i)
            .copied()
            .unwrap_or([0.0; geraete::GERAET_PARAM_MAX]);
        let Some(stufe) = self.spur.stufen.get_mut(i) else {
            return;
        };
        if stufe.art() == art {
            return;
        }
        stufe.belege(art, self.abtastrate as f32, &zeile, davor);
        self.stufen_maske |= bit;
        self.spur.letzter[i] = (0.0, 0.0);
        self.spur.verklingend[i] = Klangzustand::Stumm;
        self.spur.verklingend_rampe[i] = 0.0;
        self.instanzstimmen.verwerfe_spur(i);
    }

    /// Die Stufen hinter der Stimmensumme für den Offline-Zwilling: derselbe Aufruf wie in der Mischschleife,
    /// auf dem Bus der Spur (`busse[i]` = Stimme `i`), vor dem kanonischen Kanal. Mit einem Abgriff
    /// ([`StereoStimmenAbgriff`]) rechnet die Mischschleife sie nicht. Einmal je Frame, nur Worker.
    pub(crate) fn wende_spurstufen_an(&mut self, busse: &mut [(f32, f32)]) {
        let mut maske = self.stufen_maske;
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            if let (Some(stufe), Some(bus)) = (self.spur.stufen.get_mut(i), busse.get_mut(i)) {
                *bus = stufe.schritt(bus.0, bus.1);
            }
        }
    }

    /// Ob irgendeine Spur eine Stufe hinter ihrer Stimmensumme trägt.
    pub(crate) fn hat_spurstufen(&self) -> bool {
        self.stufen_maske != 0
    }

    /// Die Stufe der Spur `i` als Vorlage für einen eigenen Bus (Arrangement: mehrere Instanzen eines Musters auf
    /// derselben Spur, jede mit ihrem Bus) und ihre Regler samt Fahrten in diesem Frame. Nur Worker.
    pub(crate) fn spurstufe_von(
        &self,
        i: usize,
    ) -> Option<(
        geraete::spurstufe::SpurstufenArt,
        [f32; geraete::GERAET_PARAM_MAX],
    )> {
        if self.stufen_maske & 1u64.checked_shl(i as u32)? == 0 {
            return None;
        }
        let art = self.spur.stufen.get(i)?.art();
        let stimme = (*self.geraet_art.get(i)?)?;
        Some((art, self.geraet_werte_fuer(i, stimme)))
    }

    /// Die Kennung ist von der Tonhoehe getrennt: zwei gleiche Noten, zwei
    /// Clipinstanzen und zwei Loopdurchlaeufe bleiben unabhaengig. Im Callback werden
    /// nur feste Pools beschrieben.
    pub fn starte_instanz(
        &mut self,
        spur: Stimme,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
    ) -> Option<Stimmenkennung> {
        self.starte_instanz_mit(spur, id, note, velocity, dauer, false)
    }

    /// Wie [`Self::starte_instanz`]. `nachgeholt`: Der Anschlag klingt, löst aber nichts mehr aus: kein Pumpen, kein
    /// Takttor, wie im Render.
    fn starte_instanz_mit(
        &mut self,
        spur: Stimme,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
        nachgeholt: bool,
    ) -> Option<Stimmenkennung> {
        let (silbe, ticks) = std::mem::take(&mut self.silbe);
        if !self.gibt_es(spur) || spur.index() >= self.aktive_stimmen {
            return None;
        }
        let i = spur.index();
        if velocity == 0
            || (!self.spur.clips[i].belegt()
                && matches!(self.spur.klang_vorlagen[i], Klangzustand::Stumm))
        {
            return None;
        }
        self.schneide_gruppe(spur);
        let kennung = match self.spur.klang_vorlagen[i] {
            // Gerätestimmen ohne Clip (oder mit ihm als Material): roher Anschlag, Werte und Saat der Spur,
            // Bindung.
            Klangzustand::Geraet(g) if !self.clip_klingt(i) => {
                self.regler_uebergeben_an(i);
                let saat = self.naechste_geraet_saat(i);
                let mut werte = self.geraet_werte_fuer(i, g.stimme());
                g.stimme().singe_silbe(&mut werte, silbe, ticks);
                self.gib_stufe_werte(i, &werte);
                let frame = self.frame_im_lauf();
                let metall = geraete::Metallquelle {
                    frame,
                    takt: self.geraete_takt(frame),
                    tabellen: Some(self.metall),
                    thanatos: Some(self.thanatos),
                };
                self.instanzstimmen
                    .starte_geraet(i, id, note, velocity, dauer, g, &werte, saat, metall)
            }
            vorlage => self.instanzstimmen.starte(
                i,
                id,
                note,
                velocity,
                dauer,
                vorlage,
                &self.spur.clips[i],
            ),
        };
        // Die Summe kann gewachsen sein; der Mixer fragt am Ende des Frames (siehe `schlage_an`).
        if kennung.is_some() {
            self.live_budget.instanz_gestartet();
            // Der Ducker, wie im Raster: nur ein Anschlag, der wirklich klingt.
            self.melde_anschlag(i, velocity, nachgeholt);
        }
        kennung
    }

    /// Ein Schlag der Spur schneidet die übrigen ihrer Gruppe ab (die geschlossene Hi-Hat die offene). Callback-fest:
    /// höchstens 64 Vergleiche.
    pub(crate) fn schneide_gruppe(&mut self, spur: Stimme) {
        let i = spur.index();
        let gruppe = self.spur.choke_gruppe.get(i).copied().unwrap_or(0);
        if gruppe == 0 {
            return;
        }
        let takt = self.choke_pro_frame;
        for anderer in 0..self.aktive_stimmen {
            if anderer != i && self.spur.choke_gruppe[anderer] == gruppe {
                self.spur.clips[anderer].choke(takt);
                self.instanzstimmen.choke_spur(anderer);
            }
        }
    }

    /// Ob die Spur einen Ton hält, den man auch mitten in ihm einsetzen darf: ein Klang mit Tonhöhe und Gate. Ein
    /// Trommelschlag ist an dieser Stelle vorbei, ebenso ein Einschlag im Styx. Eine Aufnahme und eine Fahrt über Takte
    /// (Styx) begännen von vorn und lägen neben dem Takt.
    pub(crate) fn haelt_ton(&self, stimme: Stimme) -> bool {
        let i = stimme.index();
        self.gibt_es(stimme)
            && self.spur.clips.get(i).is_some_and(|clip| !clip.belegt())
            && self
                .spur
                .klang_vorlagen
                .get(i)
                .is_some_and(Klangzustand::haelt_ton)
    }

    /// Ob die Spur eine Aufnahme spielt, die `vor` Geräteframes nach dem Anschlag noch läuft. Eine Aufnahme unter
    /// [`EINSTIEG_AUFNAHME_S`] ist ein Trommelschlag und an der Stelle vorbei, ein Rest unter [`EINSTIEG_REST_S`] wäre
    /// ein Stummel. Ein Sample als Material im Kokytos zählt nicht: Es klingt nicht selbst.
    pub(crate) fn liegt_in_aufnahme(&self, stimme: Stimme, note: u8, vor: u32) -> bool {
        let i = stimme.index();
        if !self.gibt_es(stimme) || i >= self.aktive_stimmen || !self.clip_klingt(i) {
            return false;
        }
        let dauer = self.spur.clips[i].klangdauer(self.instanzstimmen.sample_tonfaktor(i, note));
        dauer >= EINSTIEG_AUFNAHME_S * self.abtastrate
            && dauer - f64::from(vor) >= EINSTIEG_REST_S * self.abtastrate
    }

    /// Startet eine Note mitten in ihrer Aufnahme: derselbe Anschlag wie [`Self::starte_instanz`], gelesen ab der
    /// Stelle, an der die Datei nach `vor` Geräteframes stünde, mit kurzer Einblendung. Echtzeit-Zone.
    pub(crate) fn starte_in_aufnahme(
        &mut self,
        spur: Stimme,
        id: NotenInstanzId,
        note: u8,
        velocity: u8,
        dauer: NotenDauer,
        vor: u32,
    ) -> Option<Stimmenkennung> {
        self.instanzstimmen.loese_aufnahme(spur.index(), note);
        // Eine gehaltene Note zählt weiter als Anschlag, live wie offline.
        let nachgeholt = dauer == NotenDauer::OneShot;
        let kennung = self.starte_instanz_mit(spur, id, note, velocity, dauer, nachgeholt)?;
        if let Some(clip) = self.spur.clips.get(spur.index()) {
            self.instanzstimmen.steige_ein(kennung, clip, vor);
        }
        Some(kennung)
    }

    /// Wer auf einen Anschlag der Spur `i` wartet: der Ducker, die Takttore der Spuren, die Live-Ansicht, die
    /// Anschläge zählt, und die eigenen Effekte der Spur, die im Takt gehen. `nachgeholt`: Ducker und Takttore hören
    /// ihn nicht ([`Self::starte_instanz_mit`]). Höchstens 64 Vergleiche je Anschlag, nie je Frame.
    #[inline]
    fn melde_anschlag(&mut self, i: usize, staerke: u8, nachgeholt: bool) {
        if let Some((zahl, ab)) = self.anschlaege.get_mut(i) {
            *zahl = zahl.wrapping_add(1);
            *ab = self.sample;
        }
        // Der erste Ton nach Stopp oder Sprung spielt wieder im Pegel der Spur.
        if self.pegel_wartet & 1u64.checked_shl(i as u32).unwrap_or(0) != 0 {
            self.pegel_auf_grund(i);
        }
        if self.mix.clubfahrt_wartet() {
            self.mix.clubfahrt_zum_grund(true);
        }
        if !nachgeholt {
            self.mix.anschlag(i, staerke);
            for folge in &mut self.effektfolgen {
                folge.anschlag(i, staerke);
            }
        }
        let schlag = if self.laeuft {
            self.sample as f64 * self.bpm / 60.0 / self.abtastrate
        } else {
            self.laufschlag(self.ereignisframe)
        };
        if let Some(folge) = self.effektfolgen.get_mut(i) {
            folge.lage_am_anschlag(schlag);
        }
    }

    /// Der absolute Frame der Ereignisse, die als Nächstes angewendet werden: Live der Geräteframe der
    /// Ereignisleitung, offline der Frame des Renderpakets. Eine Zahl, keine Allokation.
    #[inline]
    pub(crate) fn setze_ereignisframe(&mut self, frame: u64) {
        self.ereignisframe = frame;
    }

    /// Welche Silbe der nächste Anschlag singt, ab 1, und wie lang seine Note ist (Ticks; 0: bis jemand loslässt). Silbe 0:
    /// Das Gerät entscheidet. Beides gilt für genau einen Anschlag.
    #[inline]
    pub(crate) fn setze_silbe(&mut self, silbe: u8, ticks: u32) {
        self.silbe = (silbe, ticks);
    }

    /// Beendet exakt eine Instanz.
    pub fn beende_instanz(&mut self, id: NotenInstanzId) -> bool {
        self.instanzstimmen.beende(id)
    }

    /// `#[cfg(test)]`: Im Betrieb beendet der Transportreset aus der
    /// Ereignisleitung alle Instanzen ueber [`Self::reset_instanzstimmen`] -
    /// er kommt als eigenes Ereignis auf seinem eigenen Sample. Ein
    /// generationsweises Ausblenden daneben hat keinen Aufrufer; die Tests
    /// darunter pruefen damit weiterhin, dass die Generation trennt.
    #[cfg(test)]
    pub fn beende_alle_generation(&mut self, generation: u32) -> usize {
        self.instanzstimmen.beende_generation(generation)
    }

    /// Sprung oder Stopp: Jede Instanz endet in ihrem kurzen erzwungenen Ausklang, und der Lauf fängt neu an. Der
    /// Schleifenpunkt ist keins von beiden ([`Self::schleife_von_vorn`]).
    pub fn reset_instanzstimmen(&mut self) -> usize {
        // Der Rauschstrom jeder Gerätespur beginnt wieder bei ihrer Saat.
        self.geraet_rausch = self.geraet_saat;
        let maske = self.raeume_fahrten();
        self.mix.halte_clubfahrt();
        self.pegel_wartet |= self.pegel_bahn;
        let n = self.instanzstimmen.reset();
        self.gib_geraet_werte_weiter_maske(maske);
        n
    }

    /// Der Schleifenpunkt: Nur die Fahrten des alten Umlaufs enden; was klingt, klingt weiter. Die gehaltenen Noten
    /// haben ihr Ende schon im selben Paket davor bekommen (`emit_reset`), der Rauschstrom und die Lage im Takt laufen
    /// durch — genau wie im Render, der die Umläufe hintereinanderlegt.
    pub(crate) fn schleife_von_vorn(&mut self) {
        let maske = self.raeume_fahrten();
        let klingt = !self.ruht();
        self.mix.raeume_clubfahrt(klingt);
        self.gib_alle_pegel_frei();
        self.gib_geraet_werte_weiter_maske(maske);
    }

    /// Die Naht eines Kreises von `frames` Frames: ein Schleifenpunkt, an dem jede Aufnahme endet, die mindestens so lang
    /// ist wie er. Eine eingefrorene Spur schlägt in jeder Runde neu an und läge sonst über sich selbst. Was kürzer ist, und
    /// jeder Trommelschlag, klingt aus.
    pub(crate) fn naht_im_kreis(&mut self, frames: u32) {
        self.schleife_von_vorn();
        let ab = f64::from(frames).max(EINSTIEG_AUFNAHME_S * self.abtastrate);
        self.instanzstimmen
            .loese_lange_aufnahmen(&self.spur.clips, ab);
    }

    /// Die Fahrten gehören dem Umlauf, den der Reset beendet: Die Bank wird leer, die Regler stehen wieder auf den Werten
    /// der Spur. Der Reset steht im Paket vor den Ereignissen des neuen Umlaufs (`BlockPlanner`, Span-Schleife), dessen
    /// erste Fahrt folgt also im selben Frame. Gibt die Spuren zurück, deren Werte neu gelten.
    fn raeume_fahrten(&mut self) -> u64 {
        let maske = self.fahrten.reset();
        let folgen = &mut self.effektfolgen;
        self.fx_fahrten.raeume(|z| {
            if let Some(folge) = folgen.get_mut(usize::from(z.spur)) {
                folge.fahrt_frei(z.effekt, z.kennung);
            }
        });
        maske
    }

    /// Startet eine Fahrt des Musters auf den Clubfilter. Echtzeit-Zone: feste Bank, keine Allokation.
    pub(crate) fn starte_clubfahrt(&mut self, platz: u8, strecke: FxStrecke, herkunft: Herkunft) {
        if self.ruhen.verwirft(ruhe::CLUBFILTER, platz, herkunft) {
            return;
        }
        let blende = self
            .ruhen
            .nimm_uebergabe(ruhe::CLUBFILTER, platz)
            .then(|| self.live_rampen.uebergabe_frames());
        let klingt = !self.ruht();
        self.mix
            .starte_clubfahrt(platz, strecke, herkunft.muster, blende, klingt);
    }

    /// Gibt den Clubfilter frei: Sein gespeicherter Wert gilt wieder. Ruht die Bahn, ist er schon frei.
    /// Echtzeit-Zone.
    pub(crate) fn gib_clubfahrt_frei(&mut self, platz: u8, herkunft: Herkunft) {
        if self.ruhen.verwirft(ruhe::CLUBFILTER, platz, herkunft) {
            return;
        }
        let klingt = !self.ruht();
        self.mix.gib_clubfahrt_frei(platz, klingt);
    }

    /// Startet eine Fahrt auf einen Effektregler einer Spur. Echtzeit-Zone: feste Bank, keine Allokation.
    pub(crate) fn starte_fx_fahrt(
        &mut self,
        stimme: Stimme,
        effekt: u32,
        kennung: u8,
        strecke: FxStrecke,
    ) {
        if !self.gibt_es(stimme) {
            return;
        }
        let i = stimme.index();
        let ziel = FxZiel {
            spur: i as u8,
            effekt,
            kennung,
        };
        if let Some(wert) = self.fx_fahrten.starte(ziel, strecke)
            && let Some(folge) = self.effektfolgen.get_mut(i)
        {
            folge.fahrt_wert(effekt, kennung, wert);
        }
    }

    /// Gibt einen Effektregler frei: Sein gespeicherter Wert gilt wieder. Echtzeit-Zone.
    pub(crate) fn gib_fx_fahrt_frei(&mut self, stimme: Stimme, effekt: u32, kennung: u8) {
        let i = stimme.index();
        let ziel = FxZiel {
            spur: i as u8,
            effekt,
            kennung,
        };
        if self.fx_fahrten.gib_frei(ziel)
            && let Some(folge) = self.effektfolgen.get_mut(i)
        {
            folge.fahrt_frei(effekt, kennung);
        }
    }

    /// Startet eine Reglerfahrt ohne Herkunft (Tests und Labor): [`Self::starte_fahrt_von`] mit [`Herkunft::KEINE`].
    #[cfg_attr(not(test), allow(dead_code))]
    #[allow(clippy::too_many_arguments)]
    pub fn starte_fahrt(
        &mut self,
        stimme: Stimme,
        index: u8,
        log: bool,
        stufen: bool,
        kurve: u8,
        frames: u32,
        von: f32,
        bis: f32,
        t0: f32,
        t1: f32,
    ) {
        self.starte_fahrt_von(
            stimme,
            index,
            log,
            stufen,
            kurve,
            frames,
            von,
            bis,
            t0,
            t1,
            Herkunft::KEINE,
        );
    }

    /// Startet eine Reglerfahrt auf einer Gerätespur. Echtzeit-Zone: feste Bank, keine Allokation. Laufende Töne
    /// bekommen den neuen Wert sofort und gleiten mit der Glättung ihres Geräts dorthin.
    #[allow(clippy::too_many_arguments)]
    pub fn starte_fahrt_von(
        &mut self,
        stimme: Stimme,
        index: u8,
        log: bool,
        stufen: bool,
        kurve: u8,
        frames: u32,
        von: f32,
        bis: f32,
        t0: f32,
        t1: f32,
        herkunft: Herkunft,
    ) {
        if !self.gibt_es(stimme) {
            return;
        }
        let spur = stimme.index() as u8;
        // Eine Bahn, die die Hand beim Loslassen ausgeschaltet hat, führt der laufende Plan nicht wieder ein — nur
        // diese Bahn: ihr Muster, ihr Plan, auch über die Schleife hinweg. Die Fahrt eines anderen Musters auf
        // demselben Regler gilt.
        if self.ruhen.verwirft(spur, index, herkunft) {
            return;
        }
        let war_frei = self.fahrten.muster_von(spur, index).is_none();
        let uebergabe = self.ruhen.nimm_uebergabe(spur, index);
        let maske = self.fahrten.starte_von(
            spur,
            index,
            log,
            stufen,
            kurve,
            frames,
            von,
            bis,
            t0,
            t1,
            herkunft.muster,
        );
        // Nach einer Ruhe setzt eine Fahrt nicht hart ein, sondern blendet von der Zeile ein, also vom Wert der Hand
        // (40 ms). Ohne Ruhe davor ist das Bit nie gesetzt.
        if uebergabe && war_frei && maske != 0 {
            let _ = self
                .fahrten
                .blende_ein(spur, index, self.live_rampen.uebergabe_frames());
        }
        self.gib_geraet_werte_weiter_maske(maske);
    }

    /// Gibt einen Regler einer Spur frei: Der Wert der Spur gilt wieder. Echtzeit-Zone.
    pub fn gib_fahrt_frei(&mut self, stimme: Stimme, index: u8) {
        let maske = self.fahrten.gib_frei(stimme.index() as u8, index);
        self.gib_geraet_werte_weiter_maske(maske);
    }

    /// Die Freigabe einer Bahn aus dem Plan mit ihrer Herkunft: Ruht die Bahn, ist der Regler schon frei, und die Ruhe
    /// hält weiter — nach der Freigabe kann dasselbe Muster von vorn beginnen. Echtzeit-Zone.
    pub fn gib_fahrt_frei_von(&mut self, stimme: Stimme, index: u8, herkunft: Herkunft) {
        if self.gibt_es(stimme) && self.ruhen.verwirft(stimme.index() as u8, index, herkunft) {
            return;
        }
        self.gib_fahrt_frei(stimme, index);
    }

    /// Gibt die Zeilen der Spuren einer Maske an ihre laufenden Instanzen. Höchstens 64 Bits.
    #[inline]
    fn gib_geraet_werte_weiter_maske(&mut self, mut maske: u64) {
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            self.gib_geraet_werte_weiter(i);
        }
    }

    /// Wie [`Self::gib_geraet_werte_weiter_maske`] für den Weg der Hand: auch an klingende Trommeln.
    #[inline]
    fn gib_geraet_werte_weiter_hand_maske(&mut self, mut maske: u64) {
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            self.gib_zeile_an_instanzen(i, true);
        }
    }

    /// Canonical Instrument-Grundnote und Stimmenlimit, vor dem ersten Planereignis.
    pub(crate) fn setze_instanzquellvertrag(&mut self, spur: Stimme, grundnote: u8, limit: u16) {
        self.instanzstimmen
            .setze_quellvertrag(spur.index(), grundnote, limit);
    }

    /// Setzt Poly-, Mono-, Legato- oder Glide-Spielweise einer Spur.
    pub fn setze_spielweise(&mut self, spur: Stimme, modus: StimmenModus) {
        if self.gibt_es(spur) {
            self.instanzstimmen.setze_modus(spur.index(), modus);
        }
    }

    pub fn setze_sustain(&mut self, spur: Stimme, gehalten: bool) {
        if self.gibt_es(spur) {
            self.instanzstimmen.setze_sustain(spur.index(), gehalten);
        }
    }

    /// `#[cfg(test)]`: Der Statusbericht zaehlt die Stimmen des alten
    /// 16-Schritt-Sequenzers (`aktive_stimmen`), nicht die Instanzen.
    #[cfg(test)]
    pub fn aktive_instanzstimmen(&self) -> usize {
        self.instanzstimmen.aktive_stimmen()
    }

    #[cfg(test)]
    pub(crate) fn owned_instanzprobe_fuer_test(&self) -> OwnedInstanzprobe {
        self.instanzstimmen.owned_instanzprobe()
    }

    /// Spielt eine Note auf einer Spur — ohne laufenden Sequenzer.
    ///
    /// Kompatibilitaetshuelle fuer die alte spurbezogene Klaviatur. Der feste
    /// Legacy-Schluessel behaelt ihr bisher monophones Verhalten; neue Ereignisquellen
    /// verwenden [`Self::starte_instanz`] direkt.
    pub fn spiele_note(&mut self, stimme: Stimme, note: u8, staerke: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        let velocity = (staerke.clamp(0.0, 1.0) * 127.0).round() as u8;
        self.stelle_taste();
        let _ = self.starte_instanz(
            stimme,
            NotenInstanzId::legacy(stimme.index()),
            note,
            velocity,
            NotenDauer::Gate,
        );
    }

    /// Lässt eine gespielte Note los.
    ///
    /// Wirkt nur auf Klänge mit einer ADSR — die Geräusche klingen ohnehin nach ihrer
    /// eigenen Zeit aus, und ein Loslassen wäre dort ein Abschneiden.
    pub fn beende_note(&mut self, stimme: Stimme) {
        if !self.gibt_es(stimme) {
            return;
        }
        let _ = self.beende_instanz(NotenInstanzId::legacy(stimme.index()));
    }

    /// Spielt einen einzelnen Tastendruck der Klaviatur.
    ///
    /// Anders als [`Self::spiele_note`] haengt der Schluessel nicht nur an
    /// der Spur, sondern an Spur, Tonhoehe und der fortlaufenden `instanz`
    /// der Oberflaeche. Damit stehen zwei gleichzeitige Tasten — und zwei
    /// ueberlappende Anschlaege derselben Note — nebeneinander im
    /// Stimmenpool, statt sich zu verdraengen.
    pub fn spiele_taste(&mut self, stimme: Stimme, note: u8, staerke: f32, instanz: u16) {
        if !self.gibt_es(stimme) {
            return;
        }
        let velocity = (staerke.clamp(0.0, 1.0) * 127.0).round() as u8;
        self.stelle_taste();
        let _ = self.starte_instanz(
            stimme,
            NotenInstanzId::taste(stimme.index(), note, instanz),
            note,
            velocity,
            NotenDauer::Gate,
        );
    }

    /// Laesst genau diesen Tastendruck los.
    ///
    /// `note` und `instanz` muessen dieselben sein wie beim Anschlag —
    /// sonst findet der Schluessel nichts, und es geschieht nichts. Das ist
    /// der Preis dafuer, dass ein Note-Off nie eine fremde Stimme trifft.
    pub fn beende_taste(&mut self, stimme: Stimme, note: u8, instanz: u16) {
        if !self.gibt_es(stimme) {
            return;
        }
        let _ = self.beende_instanz(NotenInstanzId::taste(stimme.index(), note, instanz));
    }

    /// Laesst alles los, was die Klaviatur haelt.
    ///
    /// Der Weg beim Verbindungsende. Projektereignisse bleiben unberuehrt.
    pub fn beende_alle_tasten(&mut self) -> usize {
        self.instanzstimmen.beende_klaviatur()
    }

    /// Wann die nächste ausstehende Ratsche einer Stimme fällig ist.
    ///
    /// Absolut aus dem Auslöser gerechnet, nie aufaddiert — dasselbe
    /// Versprechen wie im Kopf der Datei. `k = n − rest` ist die Nummer des
    /// nächsten Auslösers, und `L / n` ist bei 128 BPM und n = 3
    /// 1875 Frames; wer den Rest aufaddierte, verlöre je Ratsche einen
    /// Bruchteil und läge nach vier Takten hörbar daneben.
    #[inline]
    fn ratsche_zeit(&self, i: usize) -> u64 {
        let n = self.spur.ratsche_n[i].max(1);
        let k = f64::from(n.saturating_sub(self.spur.ratsche_rest[i]));
        self.spur.ratsche_start[i]
            .saturating_add((k * self.spur.ratsche_laenge[i] / f64::from(n)) as u64)
    }

    /// Löst alle fälligen Ratschen aus.
    ///
    /// Der Deckel ist die Stimmenzahl. Je Frame löst jede Stimme höchstens einmal
    /// aus, also höchstens `aktive_stimmen`-mal — im Callback gibt es keine unbegrenzte
    /// Schleife.
    #[inline]
    fn ratschen_ausloesen(&mut self) {
        for i in 0..self.aktive_stimmen {
            let stimme = Stimme::von_index(i);
            if self.spur.ratsche_rest[i] == 0 {
                continue;
            }
            if self.sample >= self.ratsche_zeit(i) {
                self.spur.ratsche_rest[i] -= 1;
                // Platz, Position und Humanize-Faktor gehören dem Schritt,
                // der diese Ratsche geplant hat — nicht dem, der gerade
                // läuft. Sonst läse ein Roll, der über die Schrittgrenze
                // ragt, plötzlich die Note des Nachbarn.
                self.loese_aus(
                    stimme,
                    self.spur.ratsche_platz[i],
                    self.spur.ratsche_pos[i],
                    self.spur.ratsche_humanize[i],
                );
            }
        }
        self.ratsche_naechst = self.naechste_ratsche();
    }

    /// Der früheste ausstehende Ratschen-Auslöser über alle Stimmen.
    ///
    /// `u64::MAX`, wenn keiner aussteht — und genau darauf beruht der eine
    /// Vergleich je Frame.
    #[inline]
    fn naechste_ratsche(&self) -> u64 {
        let mut naechst = u64::MAX;
        for i in 0..self.aktive_stimmen {
            if self.spur.ratsche_rest[i] > 0 {
                let ab = self.ratsche_zeit(i);
                if ab < naechst {
                    naechst = ab;
                }
            }
        }
        naechst
    }

    /// Ein Frame als Monoabbild der Summe aller Stimmen ([`mono_aus`]).
    ///
    /// Der Mixer und der Offline-Render rufen [`Self::naechstes_stereo`]; diese Hülle
    /// rufen nur Tests (und Messwerkzeuge, die ein Monosignal wollen).
    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        let (links, rechts) = self.naechstes_stereo();
        mono_aus(links, rechts)
    }

    /// Ein Frame. Gibt das Summensignal aller Stimmen zurück, je Seite.
    #[inline]
    pub fn naechstes_stereo(&mut self) -> (f32, f32) {
        self.naechstes_stereo_mit_spuren_und_mix(None, None)
    }

    /// Wie [`Self::naechstes_stereo`], mit dem Abgriff der Einzelstimmen (je Spur ihr Monoabbild).
    #[inline]
    pub(crate) fn naechstes_stereo_mit_spuren(
        &mut self,
        spuren: Option<&mut [f32; MAX_STIMMEN]>,
    ) -> (f32, f32) {
        self.naechstes_stereo_mit_spuren_und_mix(spuren, None)
    }

    pub(crate) fn naechstes_mit_spuren_und_mix(
        &mut self,
        spuren: Option<&mut [f32; MAX_STIMMEN]>,
        gain: Option<&mut StereoStimmenAbgriff<'_>>,
    ) -> f32 {
        let (links, rechts) = self.naechstes_stereo_mit_spuren_und_mix(spuren, gain);
        mono_aus(links, rechts)
    }

    /// Der eine Rechenweg. Je Spur und Frame:
    ///
    /// ```text
    /// Quelle (l, r) → Kanalzug → Effektfolge → Breite → Pan → Fader → Summe L/R
    ///                                                              └→ Send → Effektpaar → Summe L/R
    /// ```
    ///
    /// Eine Monostimme geht als `(w, w)` hinein; jede Stufe rechnet dann auf beiden Seiten dieselben
    /// Operanden in derselben Reihenfolge, die rechte Seite ist also Bit für Bit die linke.
    pub(crate) fn naechstes_stereo_mit_spuren_und_mix(
        &mut self,
        mut spuren: Option<&mut [f32; MAX_STIMMEN]>,
        gain: Option<&mut StereoStimmenAbgriff<'_>>,
    ) -> (f32, f32) {
        if let Some(werte) = spuren.as_deref_mut() {
            werte.fill(0.0);
        }
        // Die Uhr des Livebudgets (Alter und Schutz junger Töne); ohne Livebetrieb ein Vergleich.
        self.live_budget.tick();
        // Die Frist der Hand; ohne losgelassene Hand ein Vergleich.
        self.zaehle_hand_frist();
        // Die Reglerfahrten im Kontrolltakt, vor den Stimmen dieses Frames.
        //
        // Die Live-Rampen an derselben Stelle.
        let fahrt = if self.fahrten.laeuft() {
            self.fahrten.schritt()
        } else {
            0
        };
        // Die Fahrten auf Effektregler im selben Takt; ohne Fahrt ein Vergleich.
        if self.fx_fahrten.laeuft() {
            let folgen = &mut self.effektfolgen;
            self.fx_fahrten.schritt(|z, wert| {
                if let Some(folge) = folgen.get_mut(usize::from(z.spur)) {
                    folge.fahrt_wert(z.effekt, z.kennung, wert);
                }
            });
        }
        let hand = if self.live_rampen.laeuft() {
            self.live_rampen.schritt(&mut self.geraet_werte)
        } else {
            0
        };
        if fahrt & !hand != 0 {
            self.gib_geraet_werte_weiter_maske(fahrt & !hand);
        }
        if hand != 0 {
            self.gib_geraet_werte_weiter_hand_maske(hand);
        }
        // Ohne Änderung ein Vergleich.
        if self.regler_offen != 0 {
            self.regler_uebergeben();
        }
        if self.laeuft {
            let index = self.schrittindex(self.sample);
            // Ein Schritt löst genau einmal aus, egal wie lang der Block ist.
            if self.letzter_schritt != Some(index) && self.geplanter_schritt != Some(index) {
                self.plane_schritt(index);
            }
            if self.letzter_schritt != Some(index) && self.sample >= self.geplant_ab {
                self.geplanter_schritt = None;
                let vorher = self.letzter_schritt;
                self.letzter_schritt = Some(index);
                let pos = (index % SCHRITTE as u64) as usize;

                // Genau hier schaltet die Kette weiter - auf dem Schlag, nicht irgendwann daneben.
                if pos == 0 && vorher.is_some() {
                    self.kette_weiter();
                }

                // Der klingende Platz wird einmal je Schritt gelesen, nicht
                // je Stimme: Sonst koennte die Kette mitten im Schritt
                // umschalten und ein Takt bekaeme die Kick des einen und die
                // Snare des anderen Musters.
                let platz = self.klingender_platz();
                let humanize = self.geplante_staerke;
                let laenge = self.samples_pro_schritt();
                // Nur die aktiven Stimmen: Eine ruhende kostet nicht einen Schleifendurchlauf.
                for i in 0..self.aktive_stimmen {
                    let stimme = Stimme::von_index(i);
                    // Eine Stimme, die hier nicht anschlägt, behält ihre ausstehenden Ratschen.
                    if !self.spur.muster[platz][i][pos] {
                        continue;
                    }
                    // Schlägt sie dagegen selbst an, ist ihr alter Roll vorbei: „last note wins",
                    // dieselbe Regel wie beim Retrigger eines Clips.
                    self.loese_aus(stimme, platz, pos, humanize);
                    // Ein Schritt mit `n > 1` bekommt `n − 1` weitere
                    // Auslöser bei `start + k · L / n`, k = 1…n−1. Swing
                    // verschiebt den ganzen Block mit, weil `start` der
                    // schon versetzte Auslöser ist — und darum kann der
                    // Block über die Schrittgrenze hinausragen.
                    let n = self.spur.ratchet[platz][i][pos].clamp(1, RATCHET_MAX);
                    self.spur.ratsche_start[i] = self.sample;
                    self.spur.ratsche_laenge[i] = laenge;
                    self.spur.ratsche_platz[i] = platz;
                    self.spur.ratsche_pos[i] = pos;
                    self.spur.ratsche_humanize[i] = humanize;
                    self.spur.ratsche_n[i] = n;
                    self.spur.ratsche_rest[i] = if n > 1 && laenge.is_finite() && laenge > 0.0 {
                        n - 1
                    } else {
                        0
                    };
                }
                // Der früheste ausstehende Auslöser über alle Stimmen —
                // auch über die, die eben nichts getan haben.
                self.ratsche_naechst = self.naechste_ratsche();
            }
            // Die Ratschen zwischen den Schritten.
            //
            // Ein Vergleich je Frame, nicht vier: `ratsche_naechst` ist `u64::MAX`,
            // solange nichts ansteht — und das ist der Vorgabezustand.
            if self.sample >= self.ratsche_naechst {
                self.ratschen_ausloesen();
            }
            // Die Rampe im Kontrolltakt nachziehen, nicht je Sample.
            if self.sample >= self.auto_sample {
                self.auto_sample = self.sample + AUTO_INTERVALL;
                self.automation_anlegen();
            }
            self.sample += 1;
        }

        // Die Stimmen klingen auch nach dem Anhalten aus — sonst reisst der letzte Schlag
        // ab. Die Clips laufen immer mit: Eine Stimme mit Clip löst ihre gebaute
        // Entsprechung gar nicht erst aus, und die schweigt dann von selbst.
        let n = self.ausklang_stimmen;
        // Auch Gain-/Sendrampen werden nur an belegten oder durch Steuerung
        // geweckten Bits fortgeschrieben, niemals über die Speicherdecke.

        // Der Clip einer Stimme bekommt denselben Faktor wie ihr gebauter
        // Klang. Sonst spränge der Pegel in dem Moment, in dem jemand einen
        // Clip auflegt — und der Fader einer Stimme wäre nur die halbe
        // Wahrheit über sie.
        const SILENT_VOICE_SUMS: [f32; MAX_STIMMEN] = [0.0; MAX_STIMMEN];
        #[cfg(test)]
        let uhr = super::blockprobe::takt();
        // Je Seite ein Feld. Genullt und gelesen werden beide an denselben Plätzen.
        let mit_abgriff = gain.is_some();
        let (poly_mask, instanz_summe, instanz_summe_r) = if self.instanzstimmen.ruht() {
            (0, &SILENT_VOICE_SUMS, &SILENT_VOICE_SUMS)
        } else {
            let mut alt = self.instanz_maske;
            while alt != 0 {
                let i = alt.trailing_zeros() as usize;
                alt &= alt - 1;
                if let (Some(wert), Some(wert_r)) = (
                    self.instanz_summen.get_mut(i),
                    self.instanz_summen_r.get_mut(i),
                ) {
                    *wert = 0.0;
                    *wert_r = 0.0;
                }
            }
            let mask = if let Some(g) = gain {
                self.instanzstimmen.naechste_summen_stereo_mit_gain(
                    &self.spur.clips,
                    &mut self.instanz_summen,
                    &mut self.instanz_summen_r,
                    Some(g),
                )
            } else {
                self.instanzstimmen.naechste_summen_stereo(
                    &self.spur.clips,
                    &mut self.instanz_summen,
                    &mut self.instanz_summen_r,
                )
            };
            self.instanz_maske = mask;
            (mask, &self.instanz_summen, &self.instanz_summen_r)
        };
        #[cfg(test)]
        let uhr = super::blockprobe::abschnitt(super::blockprobe::A_INSTANZEN, uhr);
        // Live steht das Kennzeichen nie: ein Vergleich je Frame.
        if self.busse_extern {
            return (0.0, 0.0);
        }
        // Einmal gefragt, nicht je Spur: welche Wege laufen und wie hoch der Ducker steht. Steht ein Weg auf umgangen
        // — die Vorgabe —, kostet er diesen einen Vergleich, und die Summe bleibt Bit für Bit: Es wird nicht einmal eine
        // Null addiert, und `x + 0.0` ist für `x = -0.0` nicht `x`.
        let wege = Wege::neu(&self.stimmenfx, &mut self.mix);
        let mut akku = Busakku::default();
        // Ein Bit je laufender oder noch ausklingender Spur, nie je Platz der
        // Speicherdecke. Aufsteigende Bits bewahren die Summenreihenfolge. checked_shr
        // deckt auch die leere Maske ohne Schieben um 64 ab.
        let active = u64::MAX
            .checked_shr(u64::BITS.saturating_sub(n.min(MAX_STIMMEN) as u32))
            .unwrap_or(0);
        let mut occupied = (self.render_mask | poly_mask) & active;
        // Im Release gibt es diese Zeilen nicht.
        #[cfg(test)]
        let ohne_ueberspringen = OHNE_UEBERSPRINGEN.with(std::cell::Cell::get);
        #[cfg(test)]
        if ohne_ueberspringen {
            occupied = active;
        }
        #[cfg(test)]
        let monoweg_von_vorher = MONOWEG_VON_VORHER.with(std::cell::Cell::get);
        // Die Stufen hinter der Stimmensumme: Mit einem Abgriff rechnet sie der Aufrufer auf seinem Bus
        // ([`Self::wende_spurstufen_an`]) — hier liefe sie sonst ein zweites Mal, auf Nullen.
        let stufen = if mit_abgriff { 0 } else { self.stufen_maske };
        while occupied != 0 {
            let i = occupied.trailing_zeros() as usize;
            occupied &= occupied - 1;
            let fader = self.spur.stimme_gain[i].naechstes();
            // Sends, Zug und Bild werden hier oben gezogen und nicht erst unter Ton, aus demselben Grund wie der Fader.
            let zug = wege.zieh(i, &mut self.stimmenfx, &mut self.mix, &mut self.bild);
            let quelle_ruht = self.spur.klaenge[i].ruht()
                && self.spur.clips[i].ruht()
                && self.spur.verklingend_rampe[i] <= 0.0
                && self.spur.zug[i].ruht()
                && poly_mask & (1u64 << i) == 0
                && instanz_summe[i] == 0.0
                && instanz_summe_r[i] == 0.0
                // Die Fahne der Stufe hinter der Spur klingt wie eine Effektfahne aus.
                && (stufen & (1u64 << i) == 0 || self.spur.stufen[i].ruht())
                // Und die Leitungen der Weite: Sonst frören sie ein und klängen beim nächsten Schlag mit.
                && !self.bild.klingt(i);
            #[cfg(test)]
            let ruht = quelle_ruht
                && (FOLGE_NICHT_IN_DER_RUHE.with(std::cell::Cell::get)
                    || self.effektfolgen[i].ruht())
                && !ohne_ueberspringen;
            #[cfg(not(test))]
            let ruht = quelle_ruht && self.effektfolgen[i].ruht();
            if ruht {
                if self.spur.stimme_gain[i].ruht()
                    && self.stimmenfx.send_ruht(i)
                    && self.mix.sends_ruhen(i)
                    && self.bild.rampen_ruhen(i)
                {
                    self.render_mask &= !(1u64 << i);
                }
                continue;
            }
            self.render_mask |= 1u64 << i;
            // Jede Stimme, die wirklich gerechnet wird, zaehlt einmal.
            // Kostet im Release-Build nichts: Die Zeile gibt es dort nicht.
            #[cfg(test)]
            STIMM_RUFE.with(|c| c.set(c.get() + 1));
            // Der Klang dieser Spur — eine Verzweigung ueber seine Variante statt ueber die
            // Nummer der Spur.
            //
            // Die Leitung dieser Spur geht mit — sie und `klaenge` sind zwei verschiedene
            // Felder, der Borrow-Checker sieht das.
            let leitung = &mut self.spur.leitungen[i];
            let (mut gebaut, mut gebaut_r) = if self.spur.klaenge[i].ist_stereo() {
                self.spur.klaenge[i].naechstes_stereo_aus(leitung, &self.spur.clips[i])
            } else {
                let w = self.spur.klaenge[i].naechstes(leitung);
                (w, w)
            };
            // Der abgeloeste Klang, solange seine Rampe laeuft. Steht sie
            // auf 0 - der Normalfall -, ist das ein Vergleich und sonst
            // nichts; die Summe bleibt bitgleich.
            if self.spur.verklingend_rampe[i] > 0.0 {
                // Dieselbe Leitung, mit Absicht. Zwei lesende Saiten auf einer Spur gibt es damit
                // nicht.
                let (alt_l, alt_r) = if self.spur.verklingend[i].ist_stereo() {
                    self.spur.verklingend[i].naechstes_stereo_aus(leitung, &self.spur.clips[i])
                } else {
                    let w = self.spur.verklingend[i].naechstes(leitung);
                    (w, w)
                };
                gebaut += alt_l * self.spur.verklingend_rampe[i];
                gebaut_r += alt_r * self.spur.verklingend_rampe[i];
                self.spur.verklingend_rampe[i] -= self.choke_pro_frame;
                if self.spur.verklingend_rampe[i] <= 0.0 {
                    self.spur.verklingend_rampe[i] = 0.0;
                    // Loslassen, damit kein Filterzustand liegen bleibt,
                    // den niemand mehr saeubert.
                    self.spur.verklingend[i] = Klangzustand::Stumm;
                }
            }
            // Der Haltewert, falls ein grosses Modell die Leitung übernimmt.
            self.spur.letzter[i] = (gebaut, gebaut_r);
            // Rastergate einer Gerätestimme mit Tonhöhe: nach dem gerechneten Frame herunterzählen. Ein Folgeschritt am
            // nächsten Frame schlägt so noch vor dessen Sample an, lückenlose Sechzehntel brechen nicht ein.
            if self.geraet_gate_rest[i] > 0 {
                self.geraet_gate_rest[i] -= 1;
                if self.geraet_gate_rest[i] == 0 {
                    self.spur.klaenge[i].loslassen();
                }
            }
            // ── Die Einhaengung des Kanalzugs
            // Ein Stereoclip bringt seine zwei Seiten mit, ein Monoclip liegt auf beiden.
            let (clip, clip_r) = self.spur.clips[i].naechstes_stereo();
            let legacy = gebaut + clip;
            let legacy_r = gebaut_r + clip_r;
            self.live_budget.record_legacy_sample(
                i,
                legacy,
                legacy_r,
                !self.spur.klaenge[i].ruht() || !self.spur.clips[i].ruht(),
            );
            let quelle = if instanz_summe[i] != 0.0 {
                legacy + instanz_summe[i]
            } else {
                // Keine Addition mit null: Auch das Vorzeichen von -0.0 und
                // damit der alte 16-Step-Pfad bleiben bitgenau erhalten.
                legacy
            };
            let quelle_r = if instanz_summe_r[i] != 0.0 {
                legacy_r + instanz_summe_r[i]
            } else {
                legacy_r
            };
            // ── Die Stufe hinter der Stimmensumme
            // Ein Aufruf je Spur, nicht je Ton. Ohne Bit bleibt die Quelle Bit für Bit, wie sie ist.
            let (quelle, quelle_r) = if stufen & (1u64 << i) != 0 {
                let stufe = &mut self.spur.stufen[i];
                let aus = stufe.schritt(quelle, quelle_r);
                self.live_budget.stufe(i, !stufe.ruht());
                aus
            } else {
                (quelle, quelle_r)
            };
            #[cfg(test)]
            if monoweg_von_vorher {
                let trocken = self.spur.zug[i].durch(quelle);
                let (links, rechts) = self.effektfolgen[i].schritt(trocken, trocken);
                let stimme = if links.to_bits() == rechts.to_bits() {
                    links
                } else {
                    (links + rechts) * 0.5
                } * fader;
                if let Some(werte) = spuren.as_deref_mut() {
                    werte[i] = stimme;
                }
                akku.summe.0 += stimme;
                akku.summe.1 += stimme;
                if wege.an[0] {
                    akku.fx.0 += stimme * zug.sends[0];
                }
                continue;
            }
            // Der Zug rechnet einkanalig, solange beide Seiten gleich sind,
            // und nimmt die rechte erst mit, wenn sie abweicht (`kanalzug.rs`).
            let (trocken, trocken_r) = self.spur.zug[i].durch_stereo(quelle, quelle_r);
            let (links, rechts) = self.effektfolgen[i].schritt(trocken, trocken_r);
            // Ab hier derselbe Weg wie im Render.
            let ton = (links * fader, rechts * fader);
            let (stimme, stimme_r) =
                wege.spur(i, ton, zug, &mut self.bild, &mut self.mix, &mut akku);
            if let Some(werte) = spuren.as_deref_mut() {
                werte[i] = mono_aus(stimme, stimme_r);
            }
        }
        // Das Paar rechnet einmal, nach der Schleife — nicht je Stimme. Sein Beitrag kommt
        // je Seite zurück.
        #[cfg(test)]
        let wege = if wege.an[0] && monoweg_von_vorher {
            let nass = self.stimmenfx.schritt(akku.fx.0);
            akku.summe.0 += nass;
            akku.summe.1 += nass;
            let [_, raum, delay, glanz] = wege.an;
            Wege {
                an: [false, raum, delay, glanz],
                ..wege
            }
        } else {
            wege
        };
        #[cfg(test)]
        let uhr = super::blockprobe::abschnitt(super::blockprobe::A_SPUREN, uhr);
        let (links, rechts, auto_gain) = self.busse_schliessen(akku, wege);
        #[cfg(test)]
        super::blockprobe::abschnitt(super::blockprobe::A_BUSSE, uhr);
        self.mix.messe_summe(links, rechts, wege.duck_hoehe);
        if let Some(werte) = spuren {
            for wert in werte.iter_mut().take(n) {
                *wert = *wert * self.gain * auto_gain;
            }
        }
        (links, rechts)
    }

    /// Gibt die Summe je Seite und den Rampenwert dieses Frames (für den Spurabgriff).
    ///
    /// Echtzeit-Zone. Ein umgangener Weg wird nicht gerechnet und nicht addiert, nicht einmal eine Null — `x + 0.0` ist
    /// für `x = -0.0` nicht `x`.
    #[inline]
    fn busse_schliessen(&mut self, akku: Busakku, wege: Wege) -> (f32, f32, f32) {
        let [fx_an, raum_an, delay_an, glanz_an] = wege.an;
        // Läuft der Clubfilter, sammelt `summe` bis zu ihm, was durch ihn geht: Spuren und Rückwege.
        let filtert = wege.filter == Filterweg::An;
        let (mut summe, mut summe_r) = if filtert { akku.gefiltert } else { akku.summe };
        // Der Schlüssel für das eigene Ducking des Glanzes: die Spuren vor jedem Rückweg.
        let trocken = if filtert {
            (
                akku.summe.0 + akku.gefiltert.0,
                akku.summe.1 + akku.gefiltert.1,
            )
        } else {
            akku.summe
        };
        if fx_an {
            let (nass, nass_r) = self.stimmenfx.schritt_stereo(akku.fx.0, akku.fx.1);
            self.mix.effektpaar_kam(nass, nass_r);
            summe += nass;
            summe_r += nass_r;
        }
        // Raum, Delay und Glanz, nur nass, durch Return-Hochpass und Ducktiefe der Returns. Davor die Höhe des
        // Weichens, auch wenn gerade kein Rückweg läuft: Ihre Zeit hängt an den Spuren.
        self.mix.weichen_schritt();
        if raum_an || delay_an || glanz_an {
            let (nass, nass_r) =
                self.mix
                    .returns(akku.raum, akku.delay, akku.glanz, trocken, wege.duck_hoehe);
            summe += nass;
            summe_r += nass_r;
        }
        match wege.filter {
            Filterweg::Aus => {}
            // Nur für die Ansicht: die Spuren ohne die Kick und das, was die Rückwege eben dazugaben.
            Filterweg::Nebenher => self.mix.miss_ohne_kick(
                akku.gefiltert.0 + (summe - akku.summe.0),
                akku.gefiltert.1 + (summe_r - akku.summe.1),
            ),
            Filterweg::An => {
                let (l, r) = self.mix.filtere(summe, summe_r);
                (summe, summe_r) = (akku.summe.0 + l, akku.summe.1 + r);
            }
        }
        // Fassung 2 der Summe: der Grundpegel vor der Kette, damit ihr Limiter die Decke als True Peak am Ausgang hält
        // (in Fassung 1 senkte der Grundpegel dahinter alles um 1,94 dB). Bei Summe aus ist das bitgleich zu Fassung 1:
        // Die Kette reicht `x * gain` durch, und `(x * gain) * auto` ist `x * gain * auto`.
        if self.mix.grundpegel_vor_summe() {
            let (summe, summe_r) = self.mix.summe(summe * self.gain, summe_r * self.gain);
            let auto_gain = self.auto_gain.naechstes();
            return (summe * auto_gain, summe_r * auto_gain, auto_gain);
        }
        // Die Summenkette, nach dem Send-Rückweg, vor Grundpegel und Rampe.
        let (summe, summe_r) = self.mix.summe(summe, summe_r);
        let auto_gain = self.auto_gain.naechstes();
        (
            summe * self.gain * auto_gain,
            summe_r * self.gain * auto_gain,
            auto_gain,
        )
    }

    /// Die Busse hinter dem kanonischen Kanal. `spuren[i]` ist Stimme `i` nach Kanal und Fader, ohne Pan (der
    /// kanonische Stereokanal des Plans). Von dort an geht sie denselben Weg wie am Pult ([`Wege`]); Fader und Pan
    /// kommen aus denselben Befehlen (`projekt::seqmix`), Stumm und Solo aus demselben Tor.
    pub(crate) fn busse_nach_kanal(&mut self, spuren: &[(f32, f32)]) -> (f32, f32) {
        self.busse_nach_kanal_einzeln(spuren, &mut [], &mut [])
    }

    /// Zusammen ergeben sie die Rückgabe, solange Summenkette und Clubfilter stehen: Beide rechnen über die ganze
    /// Summe.
    pub(crate) fn busse_nach_kanal_einzeln(
        &mut self,
        spuren: &[(f32, f32)],
        einzeln: &mut [(f32, f32)],
        rueckwege: &mut [(f32, f32)],
    ) -> (f32, f32) {
        let wege = Wege::neu(&self.stimmenfx, &mut self.mix);
        let mut akku = Busakku::default();
        for (i, &ton) in spuren.iter().enumerate().take(MAX_STIMMEN) {
            let zug = wege.zieh(i, &mut self.stimmenfx, &mut self.mix, &mut self.bild);
            let ton = wege.spur(i, ton, zug, &mut self.bild, &mut self.mix, &mut akku);
            if let Some(ziel) = einzeln.get_mut(i) {
                *ziel = ton;
            }
        }
        let (links, rechts, auto_gain) = self.busse_schliessen(akku, wege);
        if !rueckwege.is_empty() {
            for (ziel, ton) in rueckwege.iter_mut().zip(self.mix.nimm_rueckwege()) {
                *ziel = ton;
            }
        }
        let faktor = self.gain * auto_gain;
        for (l, r) in einzeln.iter_mut().chain(rueckwege.iter_mut()) {
            *l *= faktor;
            *r *= faktor;
        }
        (links, rechts)
    }

    /// Stemexport: Die Rückwege gibt es ab jetzt auch einzeln. Nur im Worker, vor dem ersten Frame.
    pub(crate) fn trenne_rueckwege(&mut self) {
        self.mix.trenne_rueckwege();
    }

    /// Rechnet die Rampe des klingenden Platzes und legt sie an.
    ///
    /// Wird aus [`Self::naechstes`] gerufen, aber nur alle
    /// [`AUTO_INTERVALL`] Samples — die Begründung steht dort.
    ///
    /// Callback-fest: reine Mathematik, kein `Option`-Aufbau, keine Allokation, kein
    /// Schloss.
    #[inline]
    fn automation_anlegen(&mut self) {
        let a = self.automation[self.klingender_platz()];
        if !a.an || a.laenge == 0 {
            // Ausgeschaltet heisst: zurück auf den gebauten Klang. Ohne das bliebe der letzte
            // Rampenwert stehen, und ein abgeschalteter Filtersweep klänge weiter dumpf.
            self.auto_gain.setze_ziel(1.0);
            self.auto_filter_fuehren(0.0);
            return;
        }

        let spss = self.samples_pro_schritt();
        if spss <= 0.0 {
            return;
        }
        // Die Stelle im Takt, in Schritten — gebrochen, damit die Rampe
        // zwischen den Schritten weiterläuft und nicht springt.
        let takt = SCHRITTE as f64 * spss;
        let im_takt = (self.sample as f64 % takt) / spss;
        let t = ((im_takt - f64::from(a.start)) / f64::from(a.laenge)).clamp(0.0, 1.0) as f32;
        // Der Wert wird Ziel, nicht Zustand.
        //
        // Erreichbar ist das über [`Sequenzer::setze_automation`]: Ohne Kette ist der
        // bearbeitete Platz zugleich der klingende, also wirkt jedes Ziehen am Rampengriff
        // sofort auf den laufenden Takt.
        let wert = a.von + (a.bis - a.von) * t;

        match a.ziel {
            AutoZiel::Lautstaerke => {
                self.auto_gain.setze_ziel(wert.clamp(0.0, 1.0));
                self.auto_filter_fuehren(0.0);
            }
            AutoZiel::BassFilter => {
                self.auto_gain.setze_ziel(1.0);
                // Logarithmisch: Fünf Oktaven von FAKTOR_MIN bis FAKTOR_MAX. Linear klänge die
                // untere Hälfte des Wegs wie nichts und die obere wie alles — Frequenz wird in
                // Oktaven gehört.
                let unten = synth::FAKTOR_MIN.log2();
                let spanne = synth::FAKTOR_MAX.log2() - unten;
                self.auto_filter_fuehren(unten + spanne * wert.clamp(0.0, 1.0));
            }
        }
    }

    /// Führt den Filterfaktor einen Kontrolltakt weit an sein Ziel und legt ihn an alle
    /// Klänge.
    ///
    /// `ziel` ist der Exponent zur Basis zwei; `0.0` heisst Faktor 1,0.
    #[inline]
    fn auto_filter_fuehren(&mut self, ziel: f32) {
        self.auto_filter_log2.setze_ziel(ziel);
        let log2 = self.auto_filter_log2.naechstes();
        // Rastet der Glätter auf 0,0 ein, ist das Ergebnis exakt 1,0 — und
        // `setze_filter_faktor` steigt bei unveränderter Lage sofort aus.
        self.filter_faktor_an_alle(log2.exp2());
    }

    /// Setzt die Rampe des bearbeiteten Platzes.
    pub fn setze_automation(&mut self, a: Automation) {
        self.automation[self.bearbeitet] = Automation {
            an: a.an,
            ziel: a.ziel,
            von: a.von.clamp(0.0, 1.0),
            bis: a.bis.clamp(0.0, 1.0),
            start: a.start.min(SCHRITTE as u8 - 1),
            laenge: a.laenge.min(SCHRITTE as u8),
        };
    }

    /// Ob gerade nichts zu rechnen ist.
    ///
    /// Die vier Fader zählen mit. Sie klingen nicht, aber sie *laufen*: Solange
    /// eine Rampe unterwegs ist, gibt es etwas zu rechnen.
    pub fn ruht(&self) -> bool {
        !self.laeuft
            // Alle gebauten Klaenge, bis zur Ausklanggrenze.
            && self.spur.klaenge[..self.ausklang_stimmen]
                .iter()
                .all(Klangzustand::ruht)
            // Solange ein abgeloester Klang ausklingt, gibt es etwas zu
            // rechnen - genau wie bei einem Glaetter, der noch rampt.
            && self.spur.verklingend_rampe[..self.ausklang_stimmen]
                .iter()
                .all(|r| *r <= 0.0)
            // Bis zur AUSKLANGgrenze: Eine eben weggenommene Stimme rampt noch, und solange
            // etwas rampt, gibt es etwas zu rechnen. Darüber hinaus wird nichts geprüft — ein
            // Glätter, den niemand mehr rampt, käme nie an seinem Ziel an, und der Sequenzer
            // fände nie wieder Ruhe.
            && self.spur.clips[..self.ausklang_stimmen].iter().all(Clip::ruht)
            && self.instanzstimmen.ruht()
            // Die Fahnen der Stufen hinter den Spuren; ohne Stufe ein Vergleich.
            && self.stufen_ruhen()
            // Eine laufende Reglerfahrt muss weiterzählen, auch in einer Notenpause — sonst fröre sie ein und der
            // nächste Ton begänne mit einem veralteten Wert.
            && !self.fahrten.laeuft()
            && !self.fx_fahrten.laeuft()
            && !self.mix.clubfahrt_laeuft()
            // Ein Live-Wert gleitet auch in einer Notenpause zu Ende, sonst begänne der nächste Ton mit einem
            // Zwischenwert.
            && !self.live_rampen.laeuft()
            && self.spur.stimme_gain[..self.ausklang_stimmen]
                .iter()
                .all(Glaetter::ruht)
            // Und die Kanalzuege, aus demselben Grund wie die Fader: Ein Zug, der noch
            // ausklingt oder dessen Bandrampe noch laeuft, hat etwas zu rechnen.
            && self.spur.zug[..self.ausklang_stimmen].iter().all(StimmenZug::ruht)
            // Und das Effektpaar. Ohne Ausklanggrenze, anders als alles darüber.
            && self.stimmenfx.ruht_bis(self.ausklang_stimmen)
            // Und der Mix, ohne Ausklanggrenze wie das Effektpaar: Kurve, Returns, Summe. Die Grenze zählt in beiden nur
            // für die Rampen der Sends.
            && self.mix.ruht_bis(self.ausklang_stimmen)
            // Pan, Breite und Weite, bis zur Ausklanggrenze wie die Fader: Eine laufende Rampe
            // hat etwas zu rechnen, die Fahne der Weite auch. Ein stehender Pan nicht — er ist
            // ein Faktor, kein Zustand.
            && self.bild.ruht_bis(self.ausklang_stimmen)
            && self.effektfolgen.iter().all(super::effektfolge::KanalFolge::ruht)
            // Und die Rampe des Muster-Platzes, aus demselben Grund wie die Fader oben: Sie
            // wird geführt statt gesetzt und läuft nach `halte_an` noch ein paar Millisekunden
            // weiter. Ohne diese Zeile fröre sie an Ort und Stelle ein.
            && self.auto_gain.ruht()
    }

    /// Ob keine Stufe hinter einer Spur mehr klingt: nur die Bits der Maske, höchstens 64.
    fn stufen_ruhen(&self) -> bool {
        let mut maske = self.stufen_maske;
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            if self.spur.stufen.get(i).is_some_and(|s| !s.ruht()) {
                return false;
            }
        }
        true
    }

    /// Einmal je Block gegen Denormals in den Filtern.
    ///
    /// Die Clips stehen hier bewusst nicht. Sie rechnen keine Filter,
    /// sondern lesen und interpolieren — es gibt keinen Zustand, in dem sich
    /// eine subnormale Zahl festsetzen könnte.
    pub fn saeubere(&mut self) {
        for k in self.spur.klaenge[..self.ausklang_stimmen].iter_mut() {
            k.saeubere();
        }
        if self.instanzstimmen.saeubere() {
            self.live_budget.instanz_gestartet();
        }
        // Die Stufen hinter den Spuren.
        let mut stufen = self.stufen_maske;
        while stufen != 0 {
            let i = stufen.trailing_zeros() as usize;
            stufen &= stufen - 1;
            match self.spur.stufen.get_mut(i) {
                Some(stufe) if !stufe.frei() => stufe.saeubere(),
                _ => {
                    self.stufen_maske &= !(1u64 << i);
                    self.live_budget.stufe(i, false);
                }
            }
        }
        // Die Kanalzuege haben je neun Isolator-Filter und einen Sweep. Ein umgangener Zug
        // steigt sofort wieder aus -- sein Zustand ist leer, da setzt sich keine
        // subnormale Zahl fest.
        for z in self.spur.zug[..self.ausklang_stimmen].iter_mut() {
            z.saeubere();
        }
        // Und die Umgehung des Effektpaars nachziehen: Steht alles auf null und ist die
        // Fahne durch, wird es wieder uebersprungen. Einmal je Block, nicht je Frame - die
        // Frage achtmal je Frame zu stellen waere teurer als der Effekt selbst.
        self.stimmenfx.ordne();
        // Und der Mix: Denormals, Umgehung von Raum und Delay.
        self.mix.saeubere();
        for folge in &mut self.effektfolgen {
            folge.saeubere();
        }

        while self.ausklang_stimmen > self.aktive_stimmen {
            let i = self.ausklang_stimmen - 1;
            let still = self.spur.clips[i].ruht()
                && self.spur.stimme_gain[i].ruht()
                && self.spur.klaenge[i].ruht()
                && (self.stufen_maske & (1u64 << i) == 0 || self.spur.stufen[i].ruht())
                && self.effektfolgen[i].ruht()
                && !self.bild.klingt(i);
            if !still {
                break;
            }
            self.ausklang_stimmen = i;
        }
    }

    /// Setzt die Tonhöhe der Bass-Stimme für alle Schritte des
    /// bearbeiteten Platzes.
    ///
    /// Ein Regler, eine Tonhöhe. Wer eine Basslinie will, setzt danach einzelne
    /// Schritte um.
    pub fn setze_bass_note(&mut self, note: u8) {
        let geklemmt = note.clamp(MIN_NOTE, MAX_NOTE);
        // Der Platz, auf dem der Bass von Haus aus liegt. Liegt dort ein anderer Klang,
        // geht der Griff ins Leere statt einen fremden Klang zu verstimmen — die Noten im
        // Muster setzt er trotzdem, denn die gehoeren der Spur und nicht dem Klang.
        if let Klangzustand::Bass(b) = &mut self.spur.klaenge[Stimme::Bass.index()] {
            b.setze_note(geklemmt);
        }
        self.spur.noten[self.bearbeitet][Stimme::Bass.index()].fill(geklemmt);
    }

    /// Setzt die Tonhöhe eines Schritts einer Stimme im bearbeiteten Platz.
    pub fn setze_schritt_note(&mut self, stimme: Stimme, schritt: usize, note: u8) {
        if !self.gibt_es(stimme) {
            return;
        }
        if schritt < SCHRITTE {
            self.spur.noten[self.bearbeitet][stimme.index()][schritt] =
                note.clamp(MIN_NOTE, MAX_NOTE);
        }
    }

    /// Setzt die Notenlänge eines Schritts, in Sechzehnteln (1 bis 16).
    pub fn setze_schritt_gate(&mut self, schritt: usize, gate: u8) {
        if schritt < SCHRITTE {
            self.gates[self.bearbeitet][schritt] = gate.clamp(1, SCHRITTE as u8);
        }
    }

    /// Setzt die Anschlagstärke eines Schritts (1 bis 127).
    pub fn setze_schritt_velocity(&mut self, stimme: Stimme, schritt: usize, wert: u8) {
        if !self.gibt_es(stimme) {
            return;
        }
        if schritt < SCHRITTE {
            self.spur.velocity[self.bearbeitet][stimme.index()][schritt] = wert.clamp(1, 127);
        }
    }

    /// Die Anschlagstärken einer Stimme im bearbeiteten Platz.
    ///
    /// Nur in Tests: Der Statusbericht liest den Spiegel im Steuer-Pfad.
    #[cfg(test)]
    pub fn schritt_velocity(&self, stimme: Stimme) -> [u8; SCHRITTE] {
        if !self.gibt_es(stimme) {
            return [VELOCITY_VORGABE; SCHRITTE];
        }
        self.spur.velocity[self.bearbeitet][stimme.index()]
    }

    /// Setzt die Wiederholungszahl eines Schritts, 1 bis [`RATCHET_MAX`].
    ///
    /// Geklemmt statt abgewiesen: Der Steuer-Pfad prüft schon, und ein
    /// Index ausserhalb darf im Callback nicht stürzen.
    pub fn setze_schritt_ratchet(&mut self, stimme: Stimme, schritt: usize, anzahl: u8) {
        if !self.gibt_es(stimme) {
            return;
        }
        if schritt < SCHRITTE {
            self.spur.ratchet[self.bearbeitet][stimme.index()][schritt] =
                anzahl.clamp(1, RATCHET_MAX);
        }
    }

    /// Die Wiederholungszahlen einer Stimme im bearbeiteten Platz.
    ///
    /// Nur in Tests, wie [`Self::schritt_velocity`].
    #[cfg(test)]
    pub fn schritt_ratchets(&self, stimme: Stimme) -> [u8; SCHRITTE] {
        if !self.gibt_es(stimme) {
            return [RATCHET_VORGABE; SCHRITTE];
        }
        self.spur.ratchet[self.bearbeitet][stimme.index()]
    }

    /// Setzt die Choke-Gruppe einer Stimme, 0 bis [`CHOKE_GRUPPEN`]. 0 heisst: keine
    /// Gruppe.
    ///
    /// Gilt für das Gerät, nicht für den Platz.
    pub fn setze_choke(&mut self, stimme: Stimme, gruppe: u8) {
        if !self.gibt_es(stimme) {
            return;
        }
        self.spur.choke_gruppe[stimme.index()] = gruppe.min(CHOKE_GRUPPEN);
    }

    /// Die Choke-Gruppen aller Stimmen.
    ///
    /// Nur in Tests, wie [`Self::schritt_velocity`].
    #[cfg(test)]
    pub fn choke_gruppen(&self) -> Vec<u8> {
        self.spur.choke_gruppe.to_vec()
    }

    /// Die Notenlängen des bearbeiteten Platzes.
    ///
    /// Nur in Tests: Der Statusbericht liest den Spiegel im Steuer-Pfad.
    #[cfg(test)]
    pub fn schritt_gates(&self) -> [u8; SCHRITTE] {
        self.gates[self.bearbeitet]
    }

    /// Die Tonhöhen des bearbeiteten Platzes.
    ///
    /// Nur in Tests: Der Statusbericht liest den Spiegel im Steuer-Pfad,
    /// nicht den Callback — genau wie beim Muster.
    #[cfg(test)]
    pub fn schritt_noten(&self) -> [u8; SCHRITTE] {
        self.spur.noten[self.bearbeitet][Stimme::Bass.index()]
    }

    /// Die Tonhöhen einer Stimme im bearbeiteten Platz.
    ///
    /// Nur in Tests, wie [`Self::schritt_noten`].
    #[cfg(test)]
    pub fn schritt_noten_stimme(&self, stimme: Stimme) -> [u8; SCHRITTE] {
        if !self.gibt_es(stimme) {
            return [BASIS_NOTE; SCHRITTE];
        }
        self.spur.noten[self.bearbeitet][stimme.index()]
    }

    pub fn bass_note(&self) -> u8 {
        match &self.spur.klaenge[Stimme::Bass.index()] {
            Klangzustand::Bass(b) => b.note(),
            // Kein Bass auf seinem Platz: Dann ist die Basisnote die
            // ehrlichste Antwort — sie ist es, die der Bass beim Aufbau
            // traegt.
            _ => BASIS_NOTE,
        }
    }

    /// Welcher Klang auf einer Spur liegt.
    ///
    /// Nur in Tests — im Betrieb liest den Stand der Spiegel im Server
    /// (`state.seq_klangstand()`), wie schon bei den Choke-Gruppen.
    #[cfg(test)]
    pub fn klang(&self, stimme: Stimme) -> Klangart {
        if !self.gibt_es(stimme) {
            return Klangart::Stumm;
        }
        self.spur.klaenge[stimme.index()].art()
    }

    /// Legt einen Klang auf eine Spur.
    ///
    /// Der Zustand wird neu gebaut. Ein halb ausgeklungener Bass klingt nicht in
    /// einer Kick weiter — das waere ein Klang, den niemand gewaehlt hat.
    pub fn setze_klang(&mut self, stimme: Stimme, art: Klangart) {
        if !self.gibt_es(stimme) {
            return;
        }
        let i = stimme.index();
        self.render_mask |= 1u64 << i;
        if self.spur.klaenge[i].art() == art {
            return;
        }
        // Ein klingender Ton wird nicht abgeschnitten, er klingt aus. Ruht der alte
        // Klang ohnehin, kostet der Wechsel nichts.
        if self.spur.klaenge[i].ruht() {
            self.spur.verklingend_rampe[i] = 0.0;
        } else {
            self.loese_ab(
                i,
                traegt_leitung(art) || traegt_leitung(self.spur.klaenge[i].art()),
            );
        }
        let neu = Klangzustand::neu(art, self.abtastrate as f32);
        self.spur.klaenge[i] = neu;
        self.spur.klang_vorlagen[i] = neu;
        // Ein offenes Rastergate gehört dem alten Klang (er klingt über `verklingend` aus), nicht dem neuen.
        self.geraet_gate_rest[i] = 0;
        // Ein Griff gehört dem Regler der alten Tafel: Derselbe Platz ist im neuen Klang ein anderer Regler, und ein
        // hängendes Bit hielte dessen Fahrt an. Dasselbe gilt für die losgelassene Hand, die auf ihre Quittung
        // wartet: Sie hielte im Satz eines Musters einen fremden Regler fest.
        if let Some(griff) = self.geraet_griff.get_mut(i) {
            *griff = 0;
        }
        if let Some(nachlauf) = self.klang_nachlauf.get_mut(i) {
            *nachlauf = 0;
        }
        // Ebenso die Ruhe einer ausgeschalteten Bahn: derselbe Platz ist ein anderer Regler.
        self.ruhen.beende_spur(i as u8);
        if let Klangart::Geraet(g) = art
            && self.geraet_art[i] != Some(g)
        {
            // Die laufenden Instanzen der alten Gerätestimme bekommen ihre Zeile noch, bevor der Platz wechselt.
            self.regler_uebergeben_an(i);
            self.geraet_werte[i] = geraete::vorgaben(g);
            self.geraet_art[i] = Some(g);
            self.live_rampen.verwirf_spur(i as u8);
        }
        let stufe = match art {
            Klangart::Geraet(g) => g.merkmale().spurstufe,
            _ => geraete::spurstufe::SpurstufenArt::Keine,
        };
        self.stelle_stufe(i, stufe);
        self.live_budget
            .setze_gewicht(i, livebudget::gewicht(art), stufe.gewicht());
        self.live_budget.record_legacy_trigger(
            i,
            !self.spur.klaenge[i].ruht() || !self.spur.clips[i].ruht(),
            false,
        );
    }

    /// Stellt einen Regler des Klangs, der auf dieser Spur liegt.
    ///
    /// Liegt dort ein Klang, der diesen Regler nicht kennt, geschieht
    /// nichts — die Begründung steht bei [`Klangzustand::setze_param`].
    pub fn setze_klang_param(&mut self, stimme: Stimme, param: KlangParam, wert: f32) {
        if !self.gibt_es(stimme) {
            return;
        }
        let i = stimme.index();
        self.spur.klaenge[i].setze_param(param, wert);
        self.spur.klang_vorlagen[i].setze_param(param, wert);
        self.instanzstimmen.setze_param(i, param, wert);
    }

    /// Speichert einen Wert einer Gerätestimme: ein Live-Wert aus dem Ring (`seqGeraetParam`), der sofort gilt — der
    /// Weg der Hand für Regler, die nicht gleiten.
    ///
    /// Echtzeit-Zone. Der Steuerpfad hat gegen den Katalog geprüft; hier wird nur begrenzt, was einen Index
    /// ausserhalb oder eine nicht endliche Zahl ergäbe.
    pub fn setze_geraet_param(&mut self, stimme: Stimme, index: u8, wert: f32) {
        if !self.gibt_es(stimme) || !wert.is_finite() {
            return;
        }
        if let Some(platz) = self
            .geraet_werte
            .get_mut(stimme.index())
            .and_then(|zeile| zeile.get_mut(usize::from(index)))
        {
            *platz = wert;
        }
        // Ein gesetzter Wert gilt sofort; eine Live-Rampe auf demselben Regler endet. Ohne Rampe nichts.
        self.live_rampen.verwirf(stimme.index() as u8, index);
        self.gib_zeile_an_instanzen(stimme.index(), true);
    }

    /// Gibt die Zeile einer Gerätespur an ihre laufenden Instanzen: die sofort wirkenden Regler von Charon, Lethe und
    /// Makaria. Fahrten und Sätze gehen diesen Weg. Echtzeit-fest.
    #[inline]
    fn gib_geraet_werte_weiter(&mut self, i: usize) {
        self.gib_zeile_an_instanzen(i, false);
    }

    /// Die Zeile an die Instanzen der Gerätestimme, die die Spur gerade trägt; die Fahrten liegen darüber, solange ihr
    /// Muster klingt, ausser an Reglern, die die Hand hält. `hand`: Der Wert kommt von der Hand (Live-Wert, Rampe,
    /// Griff) — dann auch an klingende Trommeln, die die Regler mit der Wirkung `ausklang` in den Schlag nehmen
    /// (gleiche Werte ändern dort kein Bit). Ohne `hand` nur an Stimmen mit Tonhöhe (Fahrten und Sätze wirken auf
    /// Trommeln erst am nächsten Schlag) und nicht an eine klingende Styx-Fahrt: Sie behält ihre Bahn, nur die Hand
    /// zieht sie mit.
    #[inline]
    fn gib_zeile_an_instanzen(&mut self, i: usize, hand: bool) {
        let Some(Some(art)) = self.geraet_art.get(i) else {
            return;
        };
        if !hand && (!art.hat_tonhoehe() || art.ist_fahrt()) {
            return;
        }
        #[cfg(test)]
        if super::blockprobe::alt(super::blockprobe::ALT_JE_EREIGNIS) {
            self.gib_zeile_jetzt(i);
            return;
        }
        if art.hat_tonhoehe() {
            self.regler_offen |= 1u64.checked_shl(i as u32).unwrap_or(0);
        } else {
            self.gib_zeile_jetzt(i);
        }
    }

    /// Übergibt die gemerkten Zeilen, je Spur einmal — vor dem Rendern jedes Frames. Echtzeit-fest: höchstens 64 Bits.
    #[inline]
    fn regler_uebergeben(&mut self) {
        let mut maske = std::mem::take(&mut self.regler_offen);
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            self.gib_zeile_jetzt(i);
        }
    }

    /// Übergibt die gemerkte Zeile einer Spur, bevor sie die Gerätestimme wechselt: Die alten Instanzen läsen an
    /// denselben Plätzen sonst die Regler der neuen Tafel, oder ihre letzte Änderung ginge verloren.
    #[inline]
    fn regler_uebergeben_an(&mut self, i: usize) {
        let bit = 1u64.checked_shl(i as u32).unwrap_or(0);
        if self.regler_offen & bit != 0 {
            self.regler_offen &= !bit;
            self.gib_zeile_jetzt(i);
        }
    }

    /// Die Zeile einer Spur mit den Fahrten darüber an ihre laufenden Instanzen, dazu die Regler, die gerade die Hand
    /// führt. Ohne Hand kostet das einen Vergleich.
    #[inline]
    fn gib_zeile_jetzt(&mut self, i: usize) {
        if let (Some(Some(art)), Some(zeile)) = (self.geraet_art.get(i), self.geraet_werte.get(i)) {
            let art = *art;
            let mut zeile = *zeile;
            let griff = self.geraet_griff.get(i).copied().unwrap_or(0);
            let mut hand = griff | self.live_rampen.regler_der_spur(i as u8);
            if !self.fahrten.leer() {
                hand &= !self.fahrten.ueberlagere_ausser(i as u8, &mut zeile, griff);
            }
            self.instanzstimmen.setze_geraet_werte(i, art, &zeile, hand);
            self.gib_stufe_werte(i, &zeile);
        }
    }

    /// Ein Live-Wert eines Geräteknopfs: Er gleitet über den Abstand der Werte in die Zeile ([`live_rampe`]), statt zu
    /// springen — wenn der Regler stetig auf den Klang wirkt (Wirkung `sofort`, `sofortLog`, `ausklang`). Ein Regler,
    /// der erst am Anschlag oder an der nächsten Periode wirkt, ein Stufenregler, eine Spur ohne Gerätestimme und eine
    /// volle Bank gehen den Weg von [`Self::setze_geraet_param`]: Dort gibt es keine Treppe, und ein Anschlag direkt
    /// nach dem Wert hört ihn schon. Echtzeit-Zone.
    pub fn setze_geraet_param_live(&mut self, stimme: Stimme, index: u8, wert: f32) {
        if !self.gibt_es(stimme) || !wert.is_finite() {
            return;
        }
        let i = stimme.index();
        let def = match self.geraet_art.get(i) {
            Some(Some(art)) => geraete::tafel(*art).get(usize::from(index)),
            _ => None,
        };
        let stetig = def.is_some_and(|d| {
            matches!(
                d.wirkt,
                geraete::Wirkung::Sofort | geraete::Wirkung::SofortLog | geraete::Wirkung::Ausklang
            )
        });
        let log = match def.map(|d| d.kurve) {
            Some(geraete::Kurve::Log) if stetig => true,
            Some(geraete::Kurve::Lin | geraete::Kurve::Quadratisch) if stetig => false,
            _ => {
                self.setze_geraet_param(stimme, index, wert);
                return;
            }
        };
        let jetzt = self
            .geraet_werte
            .get(i)
            .and_then(|z| z.get(usize::from(index)))
            .copied()
            .unwrap_or(wert);
        if !self.live_rampen.ziel(i as u8, index, log, jetzt, wert) {
            self.setze_geraet_param(stimme, index, wert);
        }
    }

    /// Ein Live-Wert an mehrere Spuren in einem Ringeintrag. Höchstens 64 Bits, je Bit der Weg von
    /// [`Self::setze_geraet_param_live`]. Echtzeit-Zone.
    pub fn setze_geraet_param_maske(&mut self, mut maske: u64, index: u8, wert: f32) {
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            self.setze_geraet_param_live(Stimme::von_index(i), index, wert);
        }
    }

    /// Die Hand greift an einen Regler mehrerer Spuren oder lässt ihn los. Solange sie greift, überlagert keine Fahrt
    /// diesen Regler; greift sie an einen Regler, den eine Fahrt gerade führt, beginnt die Zeile an dem Wert, den die
    /// Fahrt ihm gerade gibt, und der Wert der Hand gleitet von dort. Lässt sie los, führt die Fahrt wieder — über
    /// eine Übergabe von 40 ms in Oktaven, nicht mit einem Sprung.
    pub fn setze_geraet_griff(&mut self, mut maske: u64, index: u8, an: bool) {
        let Some(bit) = 1u64.checked_shl(u32::from(index)) else {
            return;
        };
        let dauer = self.live_rampen.uebergabe_frames();
        let mut geaendert = 0u64;
        let mut losgelassen = false;
        while maske != 0 {
            let i = maske.trailing_zeros() as usize;
            maske &= maske - 1;
            if !self.gibt_es(Stimme::von_index(i)) {
                continue;
            }
            let Some(griff) = self.geraet_griff.get_mut(i) else {
                continue;
            };
            let war = *griff & bit != 0;
            if an == war {
                continue;
            }
            if an {
                *griff |= bit;
                // Der Wert, den die Instanz gerade hat: die Fahrt, während einer Übergabe die Mischung.
                if let Some(platz) = self
                    .geraet_werte
                    .get_mut(i)
                    .and_then(|z| z.get_mut(usize::from(index)))
                    && let Some(w) = self.fahrten.wert_ueber(i as u8, index, *platz)
                {
                    *platz = w;
                    self.live_rampen.verwirf(i as u8, index);
                }
                self.fahrten.beende_blende(i as u8, index);
            } else {
                *griff &= !bit;
                let _ = self.fahrten.blende_ein(i as u8, index, dauer);
                // Die Tat folgt über den Steuerpfad; bis ihre Tafel da ist, hält der Regler gegen den Satz eines
                // Musters. Ohne Tafel liest niemand das Bit.
                if let Some(nachlauf) = self.klang_nachlauf.get_mut(i) {
                    *nachlauf |= bit;
                }
                losgelassen = true;
            }
            geaendert |= 1u64 << i;
        }
        if losgelassen {
            self.starte_hand_frist();
        }
        self.gib_geraet_werte_weiter_hand_maske(geaendert);
    }

    /// `platz` ist der Musterplatz ab 1, wie das Pult zählt; 0 heisst nicht genannt — dann gilt das Muster der Strecke,
    /// die den Regler führt, sonst das klingende.
    ///
    /// Gehört der Wert in die Zeile ([`Self::wert_gilt_fuer`]: das Muster klingt, oder alle Muster teilen die Zeile),
    /// greift die Hand zuerst — die Zeile beginnt am gehörten Wert der Fahrt, und der Wert gleitet von dort, auch
    /// ohne Zug davor —, dann gibt die Strecke des Musters den Regler frei: Es gilt die Zeile, also die Hand. Führt ihn
    /// die Strecke eines anderen Musters, führt sie nach dem Loslassen wieder.
    pub fn lasse_los_mit_fahrt_aus(&mut self, maske: u64, index: u8, wert: f32, platz: u8) {
        let Some(bit) = 1u64.checked_shl(u32::from(index)) else {
            return;
        };
        let genannt = u16::from(platz);
        let gilt = self.wert_gilt_fuer(genannt);
        if gilt {
            // Zuerst der Griff (die Zeile auf den gehörten Wert der Fahrt), dann der Wert.
            self.setze_geraet_griff(maske, index, true);
            self.setze_geraet_param_maske(maske, index, wert);
        } else {
            self.setze_geraet_griff(maske, index, false);
        }
        let dauer = self.live_rampen.uebergabe_frames();
        let frist = self.ruhe_frist();
        let klingend = self.ruhen.klingendes_muster();
        let mut geaendert = 0u64;
        let mut m = maske;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if !self.gibt_es(Stimme::von_index(i)) {
                continue;
            }
            let spur = i as u8;
            let im_platz = self.fahrten.muster_von(spur, index);
            let muster = if genannt != 0 {
                Some(genannt)
            } else {
                im_platz.or(klingend)
            };
            if gilt {
                if let Some(griff) = self.geraet_griff.get_mut(i) {
                    *griff &= !bit;
                }
                if im_platz.is_some() && im_platz == muster {
                    let _ = self.fahrten.gib_frei(spur, index);
                } else if im_platz.is_some() {
                    let _ = self.fahrten.blende_ein(spur, index, dauer);
                }
                if let Some(nachlauf) = self.klang_nachlauf.get_mut(i) {
                    *nachlauf |= bit;
                }
                geaendert |= 1u64 << i;
            }
            // Das Fenster der Ruhe: das laufende, wenn das Musterwechsel-Ereignis es als das des Musters kennt; sonst
            // bindet das nächste Ereignis des Musters es.
            if let Some(muster) = muster {
                let im_fenster = self.ruhen.klingt(muster) == Some(true);
                self.ruhen.setze(spur, index, muster, im_fenster, frist);
            }
        }
        if geaendert != 0 {
            self.starte_hand_frist();
        }
        self.gib_geraet_werte_weiter_hand_maske(geaendert);
    }

    /// Jede Hand lässt los: Die Fahrten führen wieder, über die Übergabe. Auch die Griffe einer anderen Sitzung.
    /// Echtzeit-Zone: höchstens 64 × 48 Bits.
    pub fn lasse_alle_griffe(&mut self) {
        let dauer = self.live_rampen.uebergabe_frames();
        let mut geaendert = 0u64;
        for (i, griff) in self.geraet_griff.iter_mut().enumerate() {
            let mut m = std::mem::take(griff);
            if m != 0 {
                // Am Verbindungsende folgt keine Tat: Der Nachlauf dieser Regler fällt mit.
                if let Some(nachlauf) = self.klang_nachlauf.get_mut(i) {
                    *nachlauf &= !m;
                }
                geaendert |= 1u64.checked_shl(i as u32).unwrap_or(0);
            }
            while m != 0 {
                let index = m.trailing_zeros() as u8;
                m &= m - 1;
                let _ = self.fahrten.blende_ein(i as u8, index, dauer);
            }
        }
        self.mix.loese_clubgriffe(Some(dauer));
        self.pegel_hand = 0;
        self.pegel_griff = 0;
        self.gib_geraet_werte_weiter_hand_maske(geaendert);
    }

    /// Löst jeden Griff ohne Übergabe: Stopp und ein ersetzter Plan — die Fahrten gehen dort ohnehin mit dem
    /// Transportreset. Echtzeit-fest: eine Füllung von 64 Wörtern.
    pub fn loese_alle_griffe(&mut self) {
        self.geraet_griff.fill(0);
        self.pegel_griff = 0;
        self.mix.loese_clubgriffe(None);
        // Ein Stopp oder ein ersetzter Plan beendet auch die Ruhe ausgeschalteter Bahnen: Was danach spielt, trägt
        // den Stand des Dokuments.
        self.ruhen.beende_alle();
    }

    /// Speichert einen ganzen Wertesatz, Spur für Spur in einem Block.
    ///
    /// Ein Regler, den die Hand gerade hält, behält seinen Wert: Ein Satz einer anderen Tat, eines Presets oder des
    /// Folgers trägt dort den alten Projektwert, und der Regler spränge unter der Hand zurück. Wechselt der Satz die
    /// Gerätestimme der Spur, gehören Griffe und Rampen der alten Tafel und enden.
    pub fn setze_geraet_satz(&mut self, satz: &geraete::GeraeteSatz) {
        for eintrag in satz.gueltige() {
            if !self.gibt_es(eintrag.stimme) || eintrag.werte.iter().any(|w| !w.is_finite()) {
                continue;
            }
            let i = eintrag.stimme.index();
            let gleiche_art = matches!(self.geraet_art.get(i), Some(Some(a)) if *a == eintrag.art);
            let gehalten = match self.geraet_griff.get_mut(i) {
                Some(griff) if gleiche_art => *griff,
                Some(griff) => {
                    *griff = 0;
                    self.regler_uebergeben_an(i);
                    self.live_rampen.verwirf_spur(i as u8);
                    // Die losgelassene Hand der alten Gerätestimme ebenso.
                    if let Some(nachlauf) = self.klang_nachlauf.get_mut(i) {
                        *nachlauf = 0;
                    }
                    self.ruhen.beende_spur(i as u8);
                    0
                }
                None => 0,
            };
            if let Some(zeile) = self.geraet_werte.get_mut(i) {
                let vorher = *zeile;
                *zeile = eintrag.werte;
                let mut m = gehalten;
                while m != 0 {
                    let k = m.trailing_zeros() as usize;
                    m &= m - 1;
                    if let (Some(platz), Some(alt)) = (zeile.get_mut(k), vorher.get(k)) {
                        *platz = *alt;
                    }
                }
                // Ein Live-Wert, der noch gleitet: Trägt der Satz sein Ziel (die Tat nach dem Loslassen),
                // gleitet er zu Ende; sonst gilt der Satz. Ohne Rampe ändert das nichts.
                self.live_rampen.nach_satz(i as u8, zeile, gehalten);
            }
            if let Some(art) = self.geraet_art.get_mut(i) {
                *art = Some(eintrag.art);
            }
            // Eine klingende Styx-Fahrt behält dabei ihre Bahn: Die Fahne eines Risers über eine Musterkante klingt wie
            // bisher, der neue Satz gilt ab dem nächsten Schlag.
            self.gib_geraet_werte_weiter(i);
            // Die Saat gilt ab sofort und ab jedem Transportreset.
            if let (Some(saat), Some(rausch)) =
                (self.geraet_saat.get_mut(i), self.geraet_rausch.get_mut(i))
                && *saat != eintrag.saat
            {
                *saat = eintrag.saat;
                *rausch = eintrag.saat;
            }
            // Der Spurpegel kommt als Faktor in den Kanalzug der Spur, wie `seqStimmeGain` — ausser die Hand hält ihn
            // gerade: Der Satz einer anderen Tat trägt noch den gespeicherten Pegel (`wende_klang_platz` fragt
            // genauso).
            let pegel_gehalten = 1u64
                .checked_shl(i as u32)
                .is_some_and(|b| self.pegel_griff & b != 0);
            if let Some(db) = eintrag
                .pegel_db
                .filter(|db| db.is_finite() && !pegel_gehalten)
            {
                self.setze_stimme_gain_aus_satz(
                    eintrag.stimme,
                    10f32.powf(db.clamp(-60.0, 12.0) / 20.0),
                    false,
                );
            }
        }
    }

    /// Tauscht die Tafel „Klang je Muster“ und gibt die verdrängte heraus — sie fährt über den Müllring zurück.
    /// Trägt die neue `sofort`, gilt ihr Satz für den klingenden Platz gleich; sonst (Aktivierung, keine Tafel)
    /// vergisst der Sequenzer den Platz, und das Aufholen des neuen Plans setzt ihn.
    ///
    /// Echtzeit-Zone: ein Zeigertausch, höchstens ein [`Self::wende_klang_platz`].
    pub fn setze_klang_tafel(
        &mut self,
        tafel: Option<Box<geraete::KlangTafel>>,
    ) -> Option<Box<geraete::KlangTafel>> {
        let sofort = tafel.as_ref().is_some_and(|t| t.sofort);
        // Die Quittung: Jede Tafel kommt nach einer Tat oder einer Aktivierung und trägt den Stand, den die Hand
        // geschrieben hat. Die losgelassene Hand und der Pegel aus der Hand halten nicht länger; eine Hand, die
        // noch greift (`geraet_griff`), übergeht der Satz weiter.
        self.klang_nachlauf.fill(0);
        self.pegel_hand = 0;
        self.hand_frist = 0;
        let alt = std::mem::replace(&mut self.klang_tafel, tafel);
        match (sofort, self.klang_platz) {
            (true, Some(platz)) => self.wende_klang_platz(platz),
            (true, None) => {}
            (false, _) => self.klang_platz = None,
        }
        alt
    }

    /// Setzt den Klangsatz des Musterplatzes `platz`: je Eintrag die Reglerzeile der Gerätespur, die Weitergabe an
    /// ihre klingenden Instanzen und — wenn der Platz ihn trägt — den Spurpegel über denselben geglätteten
    /// Stimmenkanal wie `setze_geraet_satz`. Saat und Geräteart fasst der Platz nicht an; ein Eintrag, dessen
    /// Geräteart nicht die der Zeile ist, wird übergangen. Gleiche Werte ändern kein Bit.
    pub fn wende_klang_platz(&mut self, platz: u8) {
        let Some(tafel) = self.klang_tafel.take() else {
            return;
        };
        let bisher = self.klang_platz.and_then(|p| tafel.platz(p));
        if let Some(satz) = tafel.platz(platz) {
            for e in satz.gueltige() {
                if !self.gibt_es(e.stimme) || e.werte.iter().any(|w| !w.is_finite()) {
                    continue;
                }
                let i = e.stimme.index();
                if self.geraet_art.get(i).copied().flatten() != Some(e.art) {
                    continue;
                }
                if let Some(alt) = bisher.and_then(|b| {
                    b.gueltige()
                        .iter()
                        .find(|x| x.stimme == e.stimme && x.art == e.art)
                }) {
                    self.verwirf_nachlauf_ohne_tat(i, alt);
                }
                // Die Hand vor dem Satz: Ein Regler, den sie hält oder den sie losgelassen hat und dessen Tat noch
                // nicht quittiert ist, behält seinen Wert in der Zeile; eine Live-Rampe darauf gleitet weiter.
                let gehalten = self.geraet_griff.get(i).copied().unwrap_or(0)
                    | self.klang_nachlauf.get(i).copied().unwrap_or(0);
                if let Some(zeile) = self.geraet_werte.get_mut(i) {
                    let mut neu = e.werte;
                    if gehalten != 0 {
                        for (j, (wert, jetzt)) in neu.iter_mut().zip(zeile.iter()).enumerate() {
                            if 1u64
                                .checked_shl(j as u32)
                                .is_some_and(|b| gehalten & b != 0)
                            {
                                *wert = *jetzt;
                            }
                        }
                    }
                    // Eine Live-Rampe auf einem nicht gehaltenen Regler: wie nach einem Satz.
                    self.live_rampen.nach_satz(i as u8, &mut neu, gehalten);
                    *zeile = neu;
                }
                // Was der Satz überschrieben hat, blendet nach einer Ruhe nicht von der Zeile ein.
                self.ruhen.vergiss_uebergabe(i as u8, gehalten);
                // Wie jeder Satz nur an Stimmen mit Tonhöhe: Ein Trommelschlag, der über die Kante klingt, behält
                // seinen Ausklang; der neue Satz gilt ab dem nächsten Schlag. Eine klingende Styx-Fahrt ebenso.
                self.gib_geraet_werte_weiter(i);
                // Der Pegel aus der Hand bis zur Quittung und die Hand, die ihn hält: Beide übergeht der
                // Satz.
                let pegel_gehalten = 1u64
                    .checked_shl(i as u32)
                    .is_some_and(|b| (self.pegel_hand | self.pegel_griff) & b != 0);
                if let Some(faktor) = e.pegel.filter(|f| f.is_finite())
                    && !pegel_gehalten
                {
                    // Klingt die Stimme gerade gar nicht (Planstart aus dem Stand, Kante in der Pause), gilt der Pegel
                    // sofort. Klingt sie, gleitet er (kein Knacks).
                    let sofort = self.stimme_ruht(i) && !klang_gleitet_immer();
                    self.setze_stimme_gain_aus_satz(e.stimme, faktor, sofort);
                }
            }
            self.klang_platz = Some(platz);
        }
        self.klang_tafel = Some(tafel);
    }

    /// Ein losgelassener Regler, nach dem keine Tat kommt: Abbruch mit Escape oder `pointercancel`, ein Zug zurück auf
    /// den Startwert, Loslassen ohne Änderung. Ein Wert, den die Hand wirklich geändert hat, hält weiter bis zur
    /// Quittung oder bis zur Frist.
    ///
    /// Echtzeit-fest: höchstens 48 Bits, keine Allokation, kein Panikpfad.
    fn verwirf_nachlauf_ohne_tat(&mut self, i: usize, alt: &geraete::KlangEintrag) {
        let (Some(nachlauf), Some(zeile)) =
            (self.klang_nachlauf.get_mut(i), self.geraet_werte.get(i))
        else {
            return;
        };
        let mut m = *nachlauf;
        while m != 0 {
            let j = m.trailing_zeros();
            m &= m - 1;
            let Some(&satz) = alt.werte.get(j as usize) else {
                continue;
            };
            let hand = self
                .live_rampen
                .ziel_von(i as u8, j as u8)
                .or_else(|| zeile.get(j as usize).copied());
            // Dieselbe Zahl auf dem Weg über JSON und f32, bis auf Rundung der Live-Rampe.
            if hand.is_some_and(|h| (h - satz).abs() <= 1e-5 * satz.abs().max(1.0)) {
                *nachlauf &= !(1u64 << j);
            }
        }
    }

    #[cfg(test)]
    pub fn klang_platz(&self) -> Option<u8> {
        self.klang_platz
    }

    /// `#[cfg(test)]`: Welche Stimmen einen Pegel aus der Hand tragen.
    #[cfg(test)]
    pub fn pegel_hand_maske(&self) -> u64 {
        self.pegel_hand
    }

    #[cfg(test)]
    pub fn pegel_griff_maske(&self) -> u64 {
        self.pegel_griff
    }

    /// `#[cfg(test)]`: Der Wert, den die Gerätestimme einer Spur an einem Regler gerade hört — die Zeile mit den
    /// Fahrten darüber.
    #[cfg(test)]
    pub(crate) fn gehoerter_geraetewert(&self, stimme: Stimme, index: u8) -> Option<f32> {
        let i = stimme.index();
        let art = self.geraet_art.get(i).copied().flatten()?;
        self.geraet_werte_fuer(i, art)
            .get(usize::from(index))
            .copied()
    }

    /// Die Werte einer Gerätespur für einen Anschlag. Echtzeit-fest, eine Kopie von 192 B (48 Werte).
    #[inline]
    fn geraet_werte_fuer(
        &self,
        i: usize,
        g: geraete::GeraeteStimme,
    ) -> [f32; geraete::GERAET_PARAM_MAX] {
        let mut zeile = match (self.geraet_art.get(i), self.geraet_werte.get(i)) {
            (Some(Some(art)), Some(zeile)) if *art == g => *zeile,
            _ => geraete::vorgaben(g),
        };
        // Ein Anschlag während einer Fahrt beginnt mit ihrem Wert, ausser an Reglern, die die Hand gerade hält; ohne
        // Fahrt unverändert.
        if !self.fahrten.leer() {
            let griff = self.geraet_griff.get(i).copied().unwrap_or(0);
            self.fahrten.ueberlagere_ausser(i as u8, &mut zeile, griff);
        }
        zeile
    }

    /// Die Saat des nächsten Schlags einer Gerätespur: der nächste Wert ihres Rauschstroms, nie 0. Ohne Satz ist
    /// die Saat aus dem Spurindex gemischt, damit zwei Spuren nie denselben Strom hören.
    #[inline]
    fn naechste_geraet_saat(&mut self, i: usize) -> u32 {
        let Some(rausch) = self.geraet_rausch.get_mut(i) else {
            return 1;
        };
        let basis = if *rausch == 0 {
            geraete::bausteine::splitmix32(0x4B45_5242 ^ i as u32)
        } else {
            *rausch
        };
        *rausch = geraete::bausteine::splitmix32(basis);
        *rausch
    }

    /// Der Laufzeitblock einer Spur, `None` für eine Spur, die es nicht gibt. Lesen
    /// werden ihn die Klangmodelle.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn geraet_werte(&self, stimme: Stimme) -> Option<&[f32; geraete::GERAET_PARAM_MAX]> {
        if !self.gibt_es(stimme) {
            return None;
        }
        self.geraet_werte.get(stimme.index())
    }

    /// Legt die Filterlage an jeden Klang, der einen Filtergriff hat.
    ///
    /// Bei der Vorgabe ist das genau einer. Wer sich einen zweiten Bass auf eine andere
    /// Spur legt, bekommt ihn mit; alles andere waere die Frage „welcher Bass ist der
    /// richtige?", und die hat keine gute Antwort.
    #[inline]
    fn filter_faktor_an_alle(&mut self, faktor: f32) {
        for k in self.spur.klaenge.iter_mut() {
            k.setze_filter_faktor(faktor);
        }
        for k in self.spur.klang_vorlagen.iter_mut() {
            k.setze_filter_faktor(faktor);
        }
        self.instanzstimmen.setze_filter_faktor(faktor);
    }
}

#[cfg(test)]
mod tests {
    // `STARTSPUREN` und nicht `MAX_STIMMEN`. So viele Spuren hat ein frischer
    // Sequenzer wirklich.
    use super::*;

    // -- Acht Stimmen ------------------------------------------

    fn nur_schritt_null(seq: &mut Sequenzer, stimme: Stimme) {
        seq.setze_bpm(128.0);
        seq.setze_schritt(stimme, 0, true);
    }

    /// Ein kurzer Sinus als Clip - laut genug, um ihn zu hoeren.
    fn tonclip(frames: usize) -> crate::decode::GeteilterTrack {
        let daten: Vec<f32> = (0..frames)
            .map(|i| (i as f32 / 48_000.0 * 440.0 * std::f32::consts::TAU).sin() * 0.8)
            .collect();
        std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            1,
            48_000,
            frames,
        ))
    }

    /// Der hoechste Betrag, den der Sequenzer in `frames` Frames abgibt.
    fn hoechster(seq: &mut Sequenzer, frames: usize) -> f32 {
        let mut hoch = 0.0f32;
        for _ in 0..frames {
            hoch = hoch.max(seq.naechstes().abs());
        }
        hoch
    }

    /// Die Behauptung, um die es geht: Eine ruhende Stimme kostet nichts.
    ///
    /// Gemessen wird an einem Sequenzer, der acht Clips traegt und in dem
    /// alle acht Stimmen auf jedem Schritt schlagen - nur die aktive Zahl
    /// wird umgestellt. Zwei getrennte Instanzen haetten den Unterschied
    /// zwischen "uebersprungen" und "nicht vorhanden" verwischt; das ist
    /// dieselbe Bauart wie in `kosten_je_kanal_sind_gemessen`.
    #[test]
    fn eine_zusaetzliche_stimme_kostet_nichts_solange_sie_ruht() {
        use std::time::Instant;

        const FRAMES: usize = 48_000;

        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        // Alle acht beladen und auf jedem Schritt schlagen lassen. Eine
        // stumme Stimme waere kein ehrlicher Vergleich.
        for i in 0..STARTSPUREN {
            let stimme = Stimme::von_index(i);
            assert!(seq.setze_clip(stimme, Some(tonclip(4_800))).is_none());
            for schritt in 0..SCHRITTE {
                seq.setze_schritt(stimme, schritt, true);
            }
        }

        // Gezaehlt, nicht gestoppt.
        //
        // Die Reihenfolge ist wesentlich: Gerechnet wird bis `ausklang_stimmen`, nicht bis
        // `aktive_stimmen` - eine weggenommene Stimme klingt aus.
        let zaehle = |seq: &mut Sequenzer, n: u8| {
            // Jede Zählung braucht einen neuen Rasteranfang. Ohne Stop ist `starte` beim
            // zweiten Lauf wirkungslos und neue Spuren schlagen erst am nächsten Schritt an.
            seq.halte_an();
            seq.setze_stimmen_zahl(n);
            seq.halte_an();
            seq.starte();
            stimm_rufe_nullen();
            let _ = hoechster(seq, 4_800);
            stimm_rufe()
        };
        let z4 = zaehle(&mut seq, VORGABE_STIMMEN as u8);
        let z8 = zaehle(&mut seq, STARTSPUREN as u8);
        assert_eq!(
            z4,
            4_800 * VORGABE_STIMMEN as u64,
            "bei vier Stimmen muessen genau vier je Frame gerechnet werden"
        );
        assert_eq!(
            z8,
            4_800 * STARTSPUREN as u64,
            "bei acht Stimmen muessen genau acht je Frame gerechnet werden"
        );
        // Und die Kontrolle zur Zaehlung selbst: Waere sie tot, stuenden hier zwei
        // Nullen.
        assert!(z8 > z4, "die Zaehlung unterscheidet nichts");

        let miss = |seq: &mut Sequenzer, n: u8| {
            seq.setze_stimmen_zahl(n);
            seq.starte();
            // Einmal warmlaufen: Der erste Durchlauf zahlt Cache-Misses.
            let _ = hoechster(seq, FRAMES / 10);
            let mut bestes = f64::INFINITY;
            for _ in 0..3 {
                let start = Instant::now();
                let hoch = hoechster(seq, FRAMES);
                let dauer = start.elapsed().as_secs_f64();
                // Der Wert wird gebraucht, sonst darf der Uebersetzer die
                // ganze Rechnung wegoptimieren.
                assert!(hoch > 0.0, "bei {n} Stimmen kam kein Ton");
                bestes = bestes.min(dauer);
            }
            bestes
        };

        let t4 = miss(&mut seq, VORGABE_STIMMEN as u8);
        let t8 = miss(&mut seq, STARTSPUREN as u8);

        println!(
            "Sequenzer-Kosten fuer 1 s Ton bei 48 kHz: \
             {VORGABE_STIMMEN} Stimmen {:.2} ms | {STARTSPUREN} Stimmen {:.2} ms | \
             je Stimme rund {:.3} ms",
            t4 * 1000.0,
            t8 * 1000.0,
            (t8 - t4) / (STARTSPUREN as f64 - VORGABE_STIMMEN as f64) * 1000.0,
        );

        // Und die Zusicherung, die das Produkt traegt.
        assert!(
            t8 < 0.2,
            "acht Stimmen brauchen {t8:.4} s fuer 1 s Ton - viel zu nah an der Frist"
        );
    }

    /// Die Decke kostet nichts, solange niemand sie benutzt.
    ///
    /// Gezählt, nicht gestoppt, dieselbe Bauart wie
    /// `eine_zusaetzliche_stimme_kostet_nichts_solange_sie_ruht`: ein Sequenzer mit
    /// allen zweiunddreissig angelegten Spuren, jede mit Klang und vier Schritten,
    /// und davon laufen erst vier, dann alle. Bei vier werden genau vier je Frame
    /// gerechnet — die Schleifen laufen bis `ausklang_stimmen`, nie bis zur Decke.
    #[test]
    fn vier_von_vierundsechzig_spuren_kosten_vier() {
        let mut seq = Sequenzer::neu_mit_spuren(MAX_STIMMEN, 48_000.0);
        seq.setze_bpm(128.0);
        for i in 0..MAX_STIMMEN {
            let stimme = Stimme::von_index(i);
            seq.setze_klang(stimme, Klangart::Pad);
            for schritt in [0, 4, 8, 12] {
                seq.setze_schritt(stimme, schritt, true);
            }
        }
        assert_eq!(seq.spur.spuren(), MAX_STIMMEN, "alle 64 sind angelegt");
        let zaehle = |seq: &mut Sequenzer, n: u8| {
            seq.halte_an();
            seq.setze_stimmen_zahl(n);
            seq.halte_an();
            seq.starte();
            stimm_rufe_nullen();
            let hoch = hoechster(seq, 4_800);
            (stimm_rufe(), hoch)
        };
        let (z4, p4) = zaehle(&mut seq, VORGABE_STIMMEN as u8);
        let (z64, p64) = zaehle(&mut seq, MAX_STIMMEN as u8);
        assert_eq!(
            z4,
            4_800 * VORGABE_STIMMEN as u64,
            "bei vier laufenden von 64 angelegten Spuren muessen genau vier je Frame gerechnet werden"
        );
        assert_eq!(
            z64,
            4_800 * MAX_STIMMEN as u64,
            "bei 64 laufenden muessen genau 64 je Frame gerechnet werden"
        );
        assert!(p4 > 0.0, "die vier Pads klingen nicht");
        assert!(
            p64 > p4,
            "64 Pads ({p64}) summieren nicht mehr als vier ({p4})"
        );
    }

    /// `blockkosten_16_32_64` und `gesamtlast_17_sequenzer` messen die
    /// unbeschränkte Diagnose. Die feste Release-Schwelle für 17 × 64 angeforderte
    /// Stimmen trägt `engine::livebudget::tests::livebudget_blockkosten`:
    /// Live-Stimmenlimit, p99 ≤ 12 % hier, kein bestes-von-N.
    ///
    /// Jede Spur liegt hinter einem `Box<[T]>`, und was diese Indirektion kostet, sagt
    /// nur die Uhr.
    #[test]
    fn sechzehn_spuren_kosten_gemessen_und_nicht_hochgerechnet() {
        use std::time::Instant;
        // Hier 32 Spuren; 64 misst blockkosten_16_32_64.
        const MEASURED_VOICES: usize = 32;

        const FRAMES: usize = 48_000;

        // Derselbe Aufbau zweimal: einmal mit Pad auf jeder Spur, einmal ohne Klang. Die
        // zweite Instanz ist die Kontrolle — sie sagt, wie viel von der Zahl unten
        // ueberhaupt der Klang ist und wie viel der feste Rest (Uhr, Kanalzug, Summe).
        let baue = |klang: Klangart| {
            let mut seq = Sequenzer::neu_mit_spuren(MEASURED_VOICES, 48_000.0);
            seq.setze_bpm(128.0);
            for i in 0..MEASURED_VOICES {
                let stimme = Stimme::von_index(i);
                seq.setze_klang(stimme, klang);
                for schritt in [0, 4, 8, 12] {
                    seq.setze_schritt(stimme, schritt, true);
                }
            }
            seq
        };
        let mut seq = baue(Klangart::Pad);

        // Erst zaehlen, dann die Uhr. Ohne diese Kontrolle koennte die
        // Uhr unten zweimal denselben Aufbau messen und die Abweichung
        // waere ein Messfehler statt eines Befunds.
        let zaehle = |seq: &mut Sequenzer, n: u8| {
            seq.halte_an();
            seq.setze_stimmen_zahl(n);
            seq.halte_an();
            seq.starte();
            stimm_rufe_nullen();
            let _ = hoechster(seq, 4_800);
            stimm_rufe()
        };
        let z8 = zaehle(&mut seq, STARTSPUREN as u8);
        let z16 = zaehle(&mut seq, MEASURED_VOICES as u8);
        assert_eq!(
            z8,
            4_800 * STARTSPUREN as u64,
            "bei acht Spuren muessen genau acht je Frame gerechnet werden"
        );
        assert_eq!(
            z16,
            4_800 * MEASURED_VOICES as u64,
            "bei {MEASURED_VOICES} Spuren muessen genau {MEASURED_VOICES} je Frame gerechnet werden"
        );

        // Gibt die beste von drei Zeiten zurueck und die Spitze.
        let miss = |seq: &mut Sequenzer, n: u8| {
            seq.setze_stimmen_zahl(n);
            seq.starte();
            // Einmal warmlaufen: Der erste Durchlauf zahlt Cache-Misses.
            let _ = hoechster(seq, FRAMES / 10);
            let mut bestes = f64::INFINITY;
            let mut spitze = 0.0f32;
            for _ in 0..3 {
                let start = Instant::now();
                let hoch = hoechster(seq, FRAMES);
                bestes = bestes.min(start.elapsed().as_secs_f64());
                // Der Wert wird gebraucht, sonst darf der Uebersetzer die
                // ganze Rechnung wegoptimieren.
                spitze = spitze.max(hoch);
            }
            (bestes, spitze)
        };

        let (t8, p8) = miss(&mut seq, STARTSPUREN as u8);
        let (t16, p16) = miss(&mut seq, MEASURED_VOICES as u8);
        // Die Kontrolle: dieselben sechzehn Spuren, dieselben Schritte,
        // nur ohne Klang.
        let mut leer = baue(Klangart::Stumm);
        let (t16_stumm, stumm_b) = miss(&mut leer, MEASURED_VOICES as u8);

        println!(
            "Sequenzer-Auslastung fuer 1 s Ton bei 48 kHz, Pad auf jeder Spur, \
             vier Schritte je Spur:\n  \
             {STARTSPUREN} Spuren {:.2} % (Spitze {p8:.3}) | \
             {MEASURED_VOICES} Spuren {:.2} % (Spitze {p16:.3}) | \
             {MEASURED_VOICES} Spuren ohne Klang {:.2} % (Spitze {stumm_b:.3})\n  \
             linear hochgerechnet waeren {MEASURED_VOICES} Spuren {:.2} %, \
             Abweichung {:+.2} Prozentpunkte; \
             der Klang selbst kostet bei {MEASURED_VOICES} Spuren {:.2} Prozentpunkte",
            t8 * 100.0,
            t16 * 100.0,
            t16_stumm * 100.0,
            t8 * 100.0 * MEASURED_VOICES as f64 / STARTSPUREN as f64,
            (t16 - t8 * MEASURED_VOICES as f64 / STARTSPUREN as f64) * 100.0,
            (t16 - t16_stumm) * 100.0,
        );

        // Die Kontrollen zur Messung selbst. Ohne sie belegte die Zahl
        // oben nur, dass eine Uhr laeuft: Der Pad muss klingen, sechzehn
        // muessen mehr summieren als acht, und die Kontrolle muss still
        // sein — sonst misst sie nicht, was sie soll.
        assert!(p8 > 0.0 && p16 > 0.0, "die Pad-Spuren klingen gar nicht");
        assert!(
            p16 > p8,
            "{MEASURED_VOICES} Pad-Spuren ({p16}) summieren nicht mehr als acht ({p8})"
        );
        assert_eq!(stumm_b, 0.0, "die Kontrolle ist nicht stumm");
        assert!(
            t16 > t16_stumm,
            "der Klang kostet nichts - dann misst diese Uhr nichts"
        );

        // Die Zusicherung, die das Produkt traegt.
        assert!(
            t16 < 0.3,
            "{MEASURED_VOICES} Spuren brauchen {t16:.4} s fuer 1 s Ton - das sprengt die 30 %"
        );
    }

    /// Ein Klang auf einer freien Spur klingt wie derselbe Klang auf seinem alten
    /// Platz.
    ///
    /// Verglichen wird Sample fuer Sample: Ein Kick ist ein Kick, egal wo er liegt.
    #[test]
    fn eine_gespielte_note_klingt_ohne_laufenden_sequenzer() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        // Die Kontrolle zuerst. Ohne sie belegte ein Pegel nur, dass
        // irgendetwas klingt — der Sequenzer könnte ja laufen.
        assert!(seq.ruht(), "die Vorbedingung stimmt nicht: es laeuft etwas");
        let still = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert_eq!(still, 0.0, "ohne Taste muss es still sein");

        seq.spiele_note(Stimme::Bass, 48, 1.0);
        let ton = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(ton > 0.01, "die gespielte Note klingt nicht: {ton}");

        // Und sie hält, bis sie losgelassen wird — eine Taste kennt keine
        // Sechzehntel. Nach `beende_note` klingt sie aus.
        seq.beende_note(Stimme::Bass);
        let _ = (0..(48_000.0f32 * 0.5) as usize)
            .map(|_| seq.naechstes())
            .count();
        assert!(seq.ruht(), "nach dem Loslassen muss der Ton ausklingen");
    }

    /// Eine gehaltene Taste hält wirklich.
    #[test]
    fn eine_gehaltene_taste_haelt_wirklich() {
        for art in [Klangart::Bass, Klangart::Acid] {
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_klang(Stimme::Bass, art);
            seq.spiele_note(Stimme::Bass, 36, 1.0);

            // Erst der Anschlag, damit die Hüllkurve ihren Abfall hinter
            // sich hat (5 ms Anstieg, 120 ms Abfall auf Sustain 0,4).
            let _ = (0..24_000).map(|_| seq.naechstes()).count();
            // Und jetzt, eine halbe Sekunde nach dem Anschlag: Es muss
            // noch klingen. Mit der festen Haltedauer von 60 ms waere hier
            // laengst Stille.
            let spaet = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
            assert!(
                spaet > 0.01,
                "{art:?}: die gehaltene Taste ist nach 0,5 s schon weg ({spaet})"
            );

            // Die Kontrolle: Losgelassen klingt sie aus - sonst
            // bewiese der Test nur, dass etwas ewig laermt.
            seq.beende_note(Stimme::Bass);
            let _ = (0..24_000).map(|_| seq.naechstes()).count();
            assert!(
                seq.ruht(),
                "{art:?}: nach dem Loslassen klingt sie immer noch"
            );
        }
    }

    /// Ein Schritt im Raster hält nicht — er hat seine Länge.
    ///
    /// Die andere Hälfte derselben Zusicherung: `HALTEN` gilt für die
    /// Taste, nicht für das Raster. Liefe ein Schritt unbegrenzt, stünde
    /// nach vier Takten alles gleichzeitig.
    #[test]
    fn ein_schritt_im_raster_haelt_nicht() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_schritt(Stimme::Bass, 0, true);
        seq.starte();
        let _ = (0..2_400).map(|_| seq.naechstes()).count();
        assert!(!seq.ruht(), "die Vorbedingung stimmt nicht");
        // Der Sequenzer laeuft weiter und loest neu aus; gemessen wird der
        // Zaehler der einen Stimme ueber `ruht` nach dem Anhalten.
        seq.halte_an();
        let _ = (0..(48_000.0f32 * 2.0) as usize)
            .map(|_| seq.naechstes())
            .count();
        assert!(seq.ruht(), "ein Rasterschritt haelt unbegrenzt");
    }

    /// Eine Spur auf `Stumm` bleibt still, auch wenn man sie spielt.
    ///
    /// Die Kontrolle zur Probe an der Oberfläche — dort ist es dieselbe
    /// Zusicherung, nur über den ganzen Weg.
    #[test]
    fn eine_stumme_spur_spielt_keine_note() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_stimmen_zahl(STARTSPUREN as u8);
        let spur = Stimme::von_index(4);
        assert_eq!(seq.klang(spur), Klangart::Stumm, "Vorbedingung");

        seq.spiele_note(spur, 48, 1.0);
        let still = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert_eq!(still, 0.0, "eine stumme Spur hat Ton gegeben: {still}");

        // Die Kontrolle: MIT Klang klingt dieselbe Taste sehr wohl.
        seq.setze_klang(spur, Klangart::Bass);
        seq.spiele_note(spur, 48, 1.0);
        let ton = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(ton > 0.01, "mit Klang muss dieselbe Taste klingen: {ton}");
    }

    /// Zwei Noten auf derselben Spur starten die Hüllkurve neu — ohne Klick.
    ///
    /// Ein neu angeschlagener Ton, der den alten abschneidet, erzeugt genau dort eine
    /// Kante.
    #[test]
    fn zwei_noten_auf_derselben_spur_starten_die_huellkurve_neu_ohne_klick() {
        fn groesster_sprung(w: &[f32]) -> f32 {
            w.windows(2)
                .map(|p| (p[1] - p[0]).abs())
                .fold(0.0f32, f32::max)
        }

        let mut seq = Sequenzer::neu(48_000.0);
        seq.spiele_note(Stimme::Bass, 36, 1.0);
        let ruhig: Vec<f32> = (0..2_400).map(|_| seq.naechstes()).collect();
        let vergleich = groesster_sprung(&ruhig);
        assert!(
            ruhig.iter().any(|x| x.abs() > 0.01),
            "die Vorbedingung stimmt nicht: es klingt nichts"
        );

        // Mitten hinein die zweite Note.
        seq.spiele_note(Stimme::Bass, 43, 1.0);
        let danach: Vec<f32> = (0..2_400).map(|_| seq.naechstes()).collect();
        let sprung = groesster_sprung(&danach);
        assert!(
            sprung < vergleich * 3.0 + 0.02,
            "die zweite Note knackt: groesster Sprung {sprung} gegen {vergleich} im ruhigen Lauf"
        );
        // Und sie klingt wirklich - sonst maesse der Test die Stille.
        assert!(
            danach.iter().any(|x| x.abs() > 0.01),
            "die zweite Note klingt gar nicht"
        );
    }

    // ── Akkorde auf der Klaviatur

    /// Ein Pad auf dem Bass — ein Klang, der hält, solange die Taste hält.
    fn klaviatur_pad() -> Sequenzer {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_klang(Stimme::Bass, Klangart::Pad);
        seq
    }

    /// Zwei Tasten auf derselben Spur klingen zusammen, und ein Loslassen trifft
    /// nur seine eigene.
    #[test]
    fn zwei_tasten_auf_einer_spur_klingen_zusammen() {
        let mut seq = klaviatur_pad();
        // Die Kontrolle zuerst — ohne sie belegte „2" nur, dass gezählt wird.
        assert_eq!(seq.aktive_instanzstimmen(), 0, "Vorbedingung");

        seq.spiele_taste(Stimme::Bass, 48, 1.0, 7);
        assert_eq!(seq.aktive_instanzstimmen(), 1);
        seq.spiele_taste(Stimme::Bass, 52, 1.0, 8);
        seq.spiele_taste(Stimme::Bass, 55, 1.0, 9);
        assert_eq!(
            seq.aktive_instanzstimmen(),
            3,
            "ein Dreiklang muss drei Stimmen halten"
        );
        let akkord = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(akkord > 0.01, "der Akkord klingt nicht: {akkord}");

        // Die mittlere los. Gewartet wird über ihren Ausklang hinaus (Pad: 0,5 s) und
        // dann aufgeräumt.
        seq.beende_taste(Stimme::Bass, 52, 8);
        let _ = (0..57_600).map(|_| seq.naechstes()).count();
        seq.saeubere();
        assert_eq!(
            seq.aktive_instanzstimmen(),
            2,
            "das Loslassen hat die Nachbarn mitgenommen"
        );
        let rest = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(
            rest > 0.01,
            "die gehaltenen Toene sind mitgestorben: {rest}"
        );

        // Eine fremde Nummer trifft nichts.
        seq.beende_taste(Stimme::Bass, 48, 99);
        let _ = (0..57_600).map(|_| seq.naechstes()).count();
        seq.saeubere();
        assert_eq!(seq.aktive_instanzstimmen(), 2, "eine fremde Nummer traf");

        seq.beende_taste(Stimme::Bass, 48, 7);
        seq.beende_taste(Stimme::Bass, 55, 9);
        let _ = (0..96_000).map(|_| seq.naechstes()).count();
        seq.saeubere();
        assert!(seq.ruht(), "nach dem Loslassen muss alles ausklingen");
    }

    /// Dieselbe Note zweimal überlappend ist möglich.
    ///
    /// Der Schlüssel trägt die Nummer des Tastendrucks, nicht die
    /// Tonhöhe — zwei gleich hohe Anschläge stehen deshalb nebeneinander.
    #[test]
    fn dieselbe_note_zweimal_ueberlappend_bleibt_zweimal() {
        let mut seq = klaviatur_pad();
        seq.spiele_taste(Stimme::Bass, 48, 1.0, 100);
        let _ = (0..2_400).map(|_| seq.naechstes()).count();
        seq.spiele_taste(Stimme::Bass, 48, 1.0, 101);
        assert_eq!(
            seq.aktive_instanzstimmen(),
            2,
            "die zweite gleiche Note hat die erste uebernommen"
        );

        // Die erste los: die zweite klingt weiter. Wieder über den Ausklang
        // hinaus gewartet, sonst zählte die erste noch mit.
        seq.beende_taste(Stimme::Bass, 48, 100);
        let _ = (0..57_600).map(|_| seq.naechstes()).count();
        seq.saeubere();
        assert_eq!(seq.aktive_instanzstimmen(), 1);
        let rest = (0..2_400).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(rest > 0.01, "die zweite Note ist mitgestorben: {rest}");
    }

    /// Der alte Draht ohne Nummer bleibt einstimmig je Spur.
    #[test]
    fn die_klaviatur_ohne_nummer_bleibt_einstimmig() {
        let mut seq = klaviatur_pad();
        seq.spiele_note(Stimme::Bass, 48, 1.0);
        seq.spiele_note(Stimme::Bass, 52, 1.0);
        let _ = (0..2_400).map(|_| seq.naechstes()).count();
        assert_eq!(
            seq.aktive_instanzstimmen(),
            1,
            "ohne Nummer darf nur eine Stimme je Spur adressierbar sein"
        );
        seq.beende_note(Stimme::Bass);
        let _ = (0..96_000).map(|_| seq.naechstes()).count();
        seq.saeubere();
        assert!(seq.ruht(), "das alte Loslassen wirkt nicht mehr");
    }

    /// „Alles los" beendet beide Wege der Klaviatur.
    ///
    /// Der Weg beim Verbindungsende. Geprüft wird, dass er beide Schlüsselarten
    /// erreicht.
    #[test]
    fn alle_tasten_aus_beendet_beide_draehte() {
        let mut seq = klaviatur_pad();
        seq.setze_klang(Stimme::Snare, Klangart::Pad);
        seq.spiele_taste(Stimme::Bass, 48, 1.0, 1);
        seq.spiele_taste(Stimme::Bass, 52, 1.0, 2);
        seq.spiele_note(Stimme::Snare, 55, 1.0);
        let _ = (0..2_400).map(|_| seq.naechstes()).count();
        assert_eq!(seq.aktive_instanzstimmen(), 3, "Vorbedingung");

        assert_eq!(seq.beende_alle_tasten(), 3, "nicht alle wurden losgelassen");
        let _ = (0..96_000).map(|_| seq.naechstes()).count();
        seq.saeubere();
        assert!(seq.ruht(), "nach 'alles los' muss es still werden");

        // Die Kontrolle: auf einem leeren Sequenzer gibt es nichts loszulassen.
        assert_eq!(seq.beende_alle_tasten(), 0);
    }

    /// Eine Taste auf einem Geräusch klingt, und die Note stört sie nicht.
    #[test]
    fn eine_taste_auf_einem_geraeusch_klingt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.spiele_note(Stimme::Kick, 60, 1.0);
        let hoch = (0..4_800).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        let mut b = Sequenzer::neu(48_000.0);
        b.spiele_note(Stimme::Kick, 24, 1.0);
        let tief = (0..4_800).fold(0.0f32, |m, _| m.max(b.naechstes().abs()));
        assert!(hoch > 0.01 && tief > 0.01, "die Kick klingt nicht");
        assert_eq!(
            hoch.to_bits(),
            tief.to_bits(),
            "ein Geraeusch haengt an der Note"
        );
        // Loslassen darf ein Geraeusch nicht abschneiden.
        let mut c = Sequenzer::neu(48_000.0);
        c.spiele_note(Stimme::Kick, 36, 1.0);
        let _ = (0..480).map(|_| c.naechstes()).count();
        c.beende_note(Stimme::Kick);
        let danach = (0..480).fold(0.0f32, |m, _| m.max(c.naechstes().abs()));
        assert!(danach > 0.0, "das Loslassen hat die Kick abgeschnitten");
    }

    #[test]
    fn kick_auf_spur_fuenf_klingt_wie_kick_auf_spur_eins() {
        // Ein Lauf mit einer angeschlagenen Spur, sonst nichts. `spur` sagt,
        // welche - und `klang`, was auf ihr liegt.
        fn lauf(spur: usize, klang: Klangart) -> Vec<f32> {
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_bpm(128.0);
            seq.setze_stimmen_zahl(STARTSPUREN as u8);
            // Alle Spuren stumm, damit nur die eine gemessene klingt - sonst
            // laege die Vorgabe (Kick, Snare, HiHat, Bass) mit im Signal.
            for i in 0..STARTSPUREN {
                seq.setze_klang(Stimme::von_index(i), Klangart::Stumm);
            }
            let s = Stimme::von_index(spur);
            seq.setze_klang(s, klang);
            seq.setze_schritt(s, 0, true);
            seq.starte();
            (0..24_000).map(|_| seq.naechstes()).collect()
        }

        let eins = lauf(0, Klangart::Kick);
        let fuenf = lauf(4, Klangart::Kick);
        assert!(
            eins.iter().any(|&x| x.abs() > 0.01),
            "die Kontrolle misst nichts: auf Spur 1 ist es still"
        );
        for (i, (a, b)) in eins.iter().zip(fuenf.iter()).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Frame {i}: Spur 1 gibt {a}, Spur 5 gibt {b} - derselbe Klang klingt verschieden"
            );
        }

        // Die Kontrolle: Dieselbe Spur auf `Stumm` ist nicht leise, sondern
        // exakt still. Ohne sie bewiese der Vergleich oben nur, dass zwei
        // Laeufe gleich sind - auch zwei stille waeren das.
        let still = lauf(4, Klangart::Stumm);
        assert!(
            still.iter().all(|&x| x == 0.0),
            "eine stumme Spur gibt Ton: Spitze {}",
            still.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
        );
    }

    #[test]
    fn die_vorgabe_belegt_die_alten_plaetze() {
        let seq = Sequenzer::neu(48_000.0);
        assert_eq!(seq.klang(Stimme::Kick), Klangart::Kick);
        assert_eq!(seq.klang(Stimme::Snare), Klangart::Snare);
        assert_eq!(seq.klang(Stimme::HiHat), Klangart::HiHat);
        assert_eq!(seq.klang(Stimme::Bass), Klangart::Bass);
        for i in STIMMEN..STARTSPUREN {
            assert_eq!(
                seq.klang(Stimme::von_index(i)),
                Klangart::Stumm,
                "Spur {i} traegt einen Klang, den vorher niemand hoerte"
            );
        }
    }

    /// Ein Klangwechsel mitten im Ton knackt nicht.
    ///
    /// Ohne Rampe lieferte der naechste Frame 0,0 statt einer fallenden Huellkurve -
    /// ein Sprung von voller Amplitude auf null.
    #[test]
    fn ein_klangwechsel_mitten_im_ton_knackt_nicht() {
        fn groesster_sprung(w: &[f32]) -> f32 {
            w.windows(2)
                .map(|p| (p[1] - p[0]).abs())
                .fold(0.0f32, f32::max)
        }

        // Ein Bass, der wirklich klingt - sonst misst der Test Stille.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_schritt(Stimme::Bass, 0, true);
        seq.starte();
        let vorher: Vec<f32> = (0..2_400).map(|_| seq.naechstes()).collect();
        let ruhig = groesster_sprung(&vorher);
        assert!(
            vorher.iter().any(|x| x.abs() > 0.01),
            "die Vorbedingung stimmt nicht: es klingt nichts"
        );

        // Mitten hinein der Wechsel auf einen Klang, der noch schweigt.
        seq.setze_klang(Stimme::Bass, Klangart::Kick);
        let danach: Vec<f32> = (0..2_400).map(|_| seq.naechstes()).collect();
        let sprung = groesster_sprung(&danach);

        // Der Ton muss ueber die Rampe verschwinden, nicht ueber die Kante.
        assert!(
            sprung < ruhig * 3.0 + 0.01,
            "der Wechsel knackt: groesster Sprung {sprung} gegen {ruhig} im ruhigen Lauf"
        );
        // Und er muss danach wirklich weg sein.
        let spaet = danach[danach.len() - 480..]
            .iter()
            .fold(0.0f32, |m, &x| m.max(x.abs()));
        assert_eq!(spaet, 0.0, "der abgeloeste Klang klingt weiter: {spaet}");

        // Die Kontrolle zur Messung selbst: Ein Wechsel auf einer
        // Spur, die gar nicht klingt, darf gar keinen Sprung erzeugen.
        let mut still = Sequenzer::neu(48_000.0);
        still.setze_bpm(128.0);
        still.starte();
        let _ = (0..480).map(|_| still.naechstes()).count();
        still.setze_klang(Stimme::Bass, Klangart::Kick);
        let leer: Vec<f32> = (0..480).map(|_| still.naechstes()).collect();
        assert_eq!(
            groesster_sprung(&leer),
            0.0,
            "ein Wechsel ohne klingenden Ton darf nichts erzeugen"
        );
    }

    /// Denselben Klang noch einmal zu waehlen schneidet keinen Ton ab.
    #[test]
    fn derselbe_klang_noch_einmal_laesst_den_ton_stehen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_schritt(Stimme::Bass, 0, true);
        seq.starte();
        let _ = (0..2_400).map(|_| seq.naechstes()).count();
        assert!(
            !seq.ruht(),
            "die Vorbedingung stimmt nicht: es klingt nichts"
        );

        // Dieselbe Art: Der Zustand bleibt, der Ton laeuft weiter.
        seq.setze_klang(Stimme::Bass, Klangart::Bass);
        let weiter = (0..480).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(weiter > 0.0, "derselbe Klang hat den Ton abgeschnitten");

        // Und die Kontrolle: Eine andere Art baut neu, der alte Ton geht.
        //
        // Der alte Klang klingt ueber CHOKE_MS (8 ms, hier 384 Frames) aus und ist danach
        // weg.
        seq.setze_klang(Stimme::Bass, Klangart::Kick);
        let rampe = (0..384).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert!(
            rampe > 0.0,
            "der Wechsel hat den alten Ton abgeschnitten statt ihn auszuklingen"
        );
        let danach = (0..480).fold(0.0f32, |m, _| m.max(seq.naechstes().abs()));
        assert_eq!(danach, 0.0, "der Wechsel hat den alten Ton stehen lassen");
    }

    /// Ein Klangwechsel legt keinen Heap an und laesst den Zustand endlich.
    #[test]
    fn klangwechsel_entgleist_nicht() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_stimmen_zahl(STARTSPUREN as u8);
        for i in 0..STARTSPUREN {
            seq.setze_schritt(Stimme::von_index(i), i % SCHRITTE, true);
        }
        seq.starte();
        let arten = [
            Klangart::Kick,
            Klangart::Snare,
            Klangart::HiHat,
            Klangart::Bass,
            Klangart::Stumm,
        ];
        for runde in 0..200 {
            let art = arten[runde % arten.len()];
            seq.setze_klang(Stimme::von_index(runde % STARTSPUREN), art);
            for _ in 0..240 {
                let x = seq.naechstes();
                assert!(x.is_finite() && x.abs() < 4.0, "entgleist bei {runde}: {x}");
            }
        }
    }

    /// Die Leitung wird einmal belegt — beim Aufbau und nie wieder.
    ///
    /// Das ist die Zusicherung, die den Pluck ueberhaupt in die Echtzeit-Zone laesst.
    /// Gemessen wird die Adresse: Zieht der Kasten um, hat jemand neu alloziert.
    #[test]
    fn die_leitung_wird_nur_beim_aufbau_belegt() {
        use std::mem::size_of;
        assert_eq!(
            size_of::<Leitung>() * STARTSPUREN,
            524_288,
            "acht vorbereitete MIDI0-Leitungen brauchen512KiB"
        );

        let mut seq = Sequenzer::neu(48_000.0);
        let adresse = seq.spur.leitungen.as_ptr() as usize;
        for i in 0..STARTSPUREN {
            seq.setze_klang(Stimme::von_index(i), Klangart::Pluck);
            seq.setze_schritt(Stimme::von_index(i), i % SCHRITTE, true);
        }
        seq.setze_stimmen_zahl(STARTSPUREN as u8);
        seq.starte();
        for runde in 0..200 {
            let s = Stimme::von_index(runde % STARTSPUREN);
            seq.setze_klang_param(s, KlangParam::Daempfung, 0.2 + 0.01 * runde as f32);
            seq.setze_klang_param(s, KlangParam::Haerte, (runde % 10) as f32 / 10.0);
            for _ in 0..240 {
                let x = seq.naechstes();
                assert!(x.is_finite() && x.abs() < 4.0, "entgleist bei {runde}: {x}");
            }
        }
        assert_eq!(
            seq.spur.leitungen.as_ptr() as usize,
            adresse,
            "die Leitung ist umgezogen - da wurde im Betrieb alloziert"
        );
    }

    /// Zwei lesende Saiten teilen sich nie eine Leitung.
    ///
    /// Es gibt eine Leitung je Spur, aber zwei Klangzustaende: den aktiven und den
    /// ausklingenden. Dass sie sich nicht ins Gehege kommen, haengt an einer einzigen
    /// Zeile in [`Sequenzer::setze_klang`] — dem vorzeitigen Ausstieg, wenn die Art
    /// dieselbe bleibt.
    #[test]
    fn zwei_pluecke_teilen_nie_eine_leitung() {
        let mut seq = Sequenzer::neu(48_000.0);
        let s = Stimme::von_index(0);
        for art in [
            Klangart::Pluck,
            Klangart::Kick,
            Klangart::Pluck,
            Klangart::Pluck,
            Klangart::Bass,
            Klangart::Pluck,
            Klangart::Stumm,
            Klangart::Pluck,
        ] {
            seq.setze_klang(s, art);
            seq.spiele_note(s, 48, 1.0);
            for _ in 0..64 {
                let x = seq.naechstes();
                assert!(x.is_finite(), "entgleist bei {art:?}");
            }
            let doppelt = matches!(seq.spur.klaenge[0], Klangzustand::Pluck(_))
                && matches!(seq.spur.verklingend[0], Klangzustand::Pluck(_))
                && seq.spur.verklingend_rampe[0] > 0.0;
            assert!(
                !doppelt,
                "nach {art:?} liegen zwei Saiten auf derselben Leitung"
            );
        }
    }

    /// Der Klang auf dem Bass-Platz behaelt den Griff fuer die Tonhoehe.
    #[test]
    fn ein_fremder_klang_auf_dem_bassplatz_wird_nicht_verstimmt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bass_note(48);
        assert_eq!(seq.bass_note(), 48);
        // Liegt dort ein Geraeusch, geht der Griff ins Leere - aber die Noten
        // im Muster gehoeren der Spur und werden trotzdem gesetzt.
        seq.setze_klang(Stimme::Bass, Klangart::Kick);
        seq.setze_bass_note(52);
        assert_eq!(
            seq.schritt_noten_stimme(Stimme::Bass)[0],
            52,
            "die Note im Muster gehoert der Spur, nicht dem Klang"
        );
        assert_eq!(
            seq.bass_note(),
            BASIS_NOTE,
            "ohne Bass auf seinem Platz ist die Basisnote die ehrliche Antwort"
        );
    }

    #[test]
    fn vier_stimmen_sind_bitgleich_zu_vorher() {
        fn lauf(mit_befehl: bool) -> Vec<f32> {
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_bpm(128.0);
            if mit_befehl {
                seq.setze_stimmen_zahl(VORGABE_STIMMEN as u8);
            }
            for stimme in Stimme::alle_bis(STIMMEN) {
                seq.setze_schritt(stimme, stimme.index(), true);
                seq.setze_schritt(stimme, stimme.index() + 8, true);
            }
            seq.starte();
            (0..48_000).map(|_| seq.naechstes()).collect()
        }

        let ohne = lauf(false);
        let mit = lauf(true);
        assert_eq!(ohne.len(), mit.len());
        for (i, (a, b)) in ohne.iter().zip(mit.iter()).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Frame {i} weicht ab: {a} statt {b} - die Vorgabe veraendert den Klang"
            );
        }
        // Und die Kontrolle zum Vergleich selbst: Ein Lauf mit fuenf
        // Stimmen und einem Clip auf der fuenften muss sich unterscheiden -
        // sonst misst der Test zweimal dasselbe.
        let mut anders = Sequenzer::neu(48_000.0);
        anders.setze_bpm(128.0);
        anders.setze_stimmen_zahl(5);
        assert!(
            anders
                .setze_clip(Stimme::Frei(0), Some(tonclip(9_600)))
                .is_none()
        );
        for stimme in Stimme::alle_bis(STIMMEN) {
            anders.setze_schritt(stimme, stimme.index(), true);
            anders.setze_schritt(stimme, stimme.index() + 8, true);
        }
        anders.setze_schritt(Stimme::Frei(0), 0, true);
        anders.starte();
        let fuenf: Vec<f32> = (0..48_000).map(|_| anders.naechstes()).collect();
        assert!(
            ohne.iter().zip(fuenf.iter()).any(|(a, b)| a != b),
            "eine fuenfte Stimme mit Clip klingt genauso wie vier - der Vergleich misst nichts"
        );
    }

    /// Stimme 5 klingt mit Clip und schweigt ohne.
    ///
    /// Das ist die ganze Bedeutung einer freien Stimme: ein Sample-Platz, kein
    /// Instrument. Die Kontrolle steht zuerst - eine Zahl ueber null belegt nur dann
    /// etwas, wenn dieselbe Messung ohne Clip null ergibt.
    #[test]
    fn stimme_fuenf_klingt_mit_clip_und_schweigt_ohne() {
        // 20 ms bei 48 kHz - dasselbe Fenster, das die Probe misst.
        const FENSTER: usize = 960;

        let mut ohne = Sequenzer::neu(48_000.0);
        ohne.setze_stimmen_zahl(5);
        nur_schritt_null(&mut ohne, Stimme::Frei(0));
        ohne.starte();
        let leise = hoechster(&mut ohne, FENSTER);
        assert!(
            leise < 0.001,
            "eine freie Stimme ohne Clip muss schweigen, gemessen {leise}"
        );

        let mut mit = Sequenzer::neu(48_000.0);
        mit.setze_stimmen_zahl(5);
        assert!(
            mit.setze_clip(Stimme::Frei(0), Some(tonclip(9_600)))
                .is_none()
        );
        nur_schritt_null(&mut mit, Stimme::Frei(0));
        mit.starte();
        let laut = hoechster(&mut mit, FENSTER);
        assert!(
            laut > 0.1,
            "eine freie Stimme mit Clip muss klingen, gemessen {laut}"
        );

        // Ohne die fuenfte Stimme klingt derselbe Clip nicht.
        let mut zu = Sequenzer::neu(48_000.0);
        assert!(
            zu.setze_clip(Stimme::Frei(0), Some(tonclip(9_600)))
                .is_none()
        );
        nur_schritt_null(&mut zu, Stimme::Frei(0));
        zu.starte();
        let still = hoechster(&mut zu, FENSTER);
        assert!(
            still < 0.001,
            "bei vier aktiven Stimmen darf die fuenfte nicht klingen, gemessen {still}"
        );
    }

    /// Die Belegung ueber acht Stimmen.
    #[test]
    fn belegung_plaetze_traegt_acht_stimmen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_stimmen_zahl(STARTSPUREN as u8);

        // Die letzte Stimme im ersten Platz: Bit 7 im Wort 0.
        seq.waehle_platz(0);
        seq.setze_schritt(Stimme::Frei(3), 5, true);
        let worte = seq.belegung_plaetze();
        assert_eq!(worte[0], 1 << (STARTSPUREN - 1), "Bit 7 im Wort 0");
        assert_eq!(worte[1], 0, "die uebrigen Plaetze bleiben leer");

        // `belegung` darf davon nichts mitbekommen: Es zaehlt die vier gebauten Stimmen,
        // und Stimme 8 ist keine davon.
        assert_eq!(
            seq.belegung(),
            0,
            "belegung() bedeutet weiter die vier gebauten Stimmen"
        );

        // Die Kick im letzten Platz steht in beiden - jedes an seiner Stelle.
        seq.waehle_platz(SLOTS - 1);
        seq.setze_schritt(Stimme::Kick, 0, true);
        assert_eq!(
            seq.belegung_plaetze()[SLOTS - 1],
            1,
            "Bit 0 im letzten Wort"
        );
        assert_eq!(
            seq.belegung(),
            1 << ((SLOTS - 1) * STIMMEN),
            "und dasselbe an der alten Stelle"
        );
    }

    /// Eine Stimme, die weggenommen wird, klingt AUS - sie wird nicht abgeschnitten.
    ///
    /// Und sie verstummt wirklich (sonst waere der Knopf wirkungslos).
    #[test]
    fn eine_weggenommene_stimme_klingt_aus_und_ruht() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_stimmen_zahl(5);
        // Ein Dauerton, kein Sinus: Ein Sinus koennte zufaellig gerade am
        // Nulldurchgang stehen, wenn die Stimme faellt - dann waere jeder
        // Schnitt klicklos, und der Test bewiese nichts.
        assert!(
            seq.setze_clip(Stimme::Frei(0), Some(dauerton_kurz(0.8, 48_000)))
                .is_none()
        );
        nur_schritt_null(&mut seq, Stimme::Frei(0));
        seq.starte();
        assert!(
            hoechster(&mut seq, 960) > 0.1,
            "die fuenfte Stimme muss klingen"
        );

        // Die naechsten 960 Frames einzeln ansehen: Hier faellt die Rampe.
        seq.setze_stimmen_zahl(VORGABE_STIMMEN as u8);
        let mut vorher = seq.naechstes();
        let mut sprung = 0.0f32;
        let mut rest = 0.0f32;
        let mut zwischen = 0usize;
        for i in 0..960 {
            let jetzt = seq.naechstes();
            sprung = sprung.max((jetzt - vorher).abs());
            // Frames auf halbem Weg: Sie gibt es nur, wenn wirklich gerampt
            // wird.
            if jetzt.abs() > 0.02 && jetzt.abs() < 0.7 {
                zwischen += 1;
            }
            // Die Choke-Rampe braucht 8 ms = 384 Frames. Was danach kommt,
            // muss still sein.
            if i > 400 {
                rest = rest.max(jetzt.abs());
            }
            vorher = jetzt;
        }
        assert!(
            sprung < 0.05,
            "beim Wegnehmen sprang das Signal um {sprung} - das klickt"
        );
        assert!(
            rest < 0.001,
            "nach der Rampe muss die Stimme schweigen, gemessen {rest}"
        );

        seq.halte_an();
        // Ausklingen lassen: Die gebauten Stimmen haben Huellkurven. Und
        // `saeubere` einmal je Block rufen, wie `Mixer::rendere` es tut -
        // nur dort zieht die Ausklanggrenze nach.
        for _ in 0..100 {
            seq.saeubere();
            let _ = hoechster(&mut seq, 480);
        }
        assert!(seq.ruht(), "der Sequenzer muss wieder Ruhe finden");
        assert_eq!(
            seq.ausklang_stimmen, VORGABE_STIMMEN,
            "und die Ausklanggrenze muss nachgezogen sein"
        );

        // Kontrolle: Ein kleiner Sprung allein belegt noch keine Rampe - er belegt ihn
        // auch dann, wenn gar nichts geklungen hat. Ein harter Schnitt haette davon null;
        // die 8-ms-Rampe hat Hunderte.
        assert!(
            zwischen > 100,
            "nur {zwischen} Frames lagen zwischen laut und still - das ist keine Rampe, sondern ein Schnitt"
        );
    }

    /// Ein Dauerton als Clip - `frames` lang derselbe Wert.
    fn dauerton_kurz(wert: f32, frames: usize) -> crate::decode::GeteilterTrack {
        std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![wert; frames].into_boxed_slice(),
            1,
            48_000,
            frames,
        ))
    }

    // -- Angleich an ein Deck ----------------------------------

    /// Die Phase laesst sich auf jede Stelle im Schlag setzen.
    #[test]
    fn die_phase_laesst_sich_setzen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.starte();

        for ziel in [0.0_f32, 0.25, 0.5, 0.75] {
            seq.phase_setzen(ziel);
            let ist = seq.phase();
            assert!(
                (ist - ziel).abs() < 0.001,
                "auf {ziel} gesetzt, steht bei {ist}"
            );
        }
    }

    /// Geschoben wird immer VORWAERTS, nie zurueck.
    ///
    /// Ein Rueckwaertssprung liesse denselben Schritt zweimal ausloesen -
    /// man hoerte einen Doppelschlag. Deshalb faltet `phase_setzen` die
    /// Differenz auf einen ganzen Schlag nach vorn.
    #[test]
    fn der_angleich_springt_nie_zurueck() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.starte();
        // Ein Stueck laufen lassen, damit der Zaehler nicht bei 0 steht.
        for _ in 0..30_000 {
            let _ = seq.naechstes();
        }

        let vorher = seq.sample;
        // Ein Ziel, das hinter der aktuellen Stelle liegt.
        let jetzt = seq.phase();
        let ziel = if jetzt > 0.5 { jetzt - 0.4 } else { 0.0 };
        seq.phase_setzen(ziel);
        assert!(
            seq.sample >= vorher,
            "der Zaehler ist zurueckgesprungen: {vorher} -> {}",
            seq.sample
        );
        assert!(
            (seq.phase() - ziel).abs() < 0.001,
            "trotz Vorwaertssprung muss die Phase stimmen"
        );
    }

    /// Nach dem Angleich klingt der naechste Schritt sofort.
    ///
    /// `letzter_schritt` merkt sich, welcher Schritt schon ausgeloest hat.
    /// Wird der Zaehler geschoben, ohne ihn zurueckzusetzen, kann der eben
    /// erreichte Schritt als erledigt gelten - und der Sequenzer schwiege
    /// einen Schritt lang.
    #[test]
    fn nach_dem_angleich_klingt_der_naechste_schritt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        // Jeder Schritt traegt die Kick.
        for s in 0..SCHRITTE {
            seq.setze_schritt(Stimme::Kick, s, true);
        }
        seq.starte();
        for _ in 0..30_000 {
            let _ = seq.naechstes();
        }

        // Kurz vor den Schlag schieben: 1 % von 24 000 Frames sind 240.
        seq.phase_setzen(0.99);

        let mut wartete = 0;
        loop {
            if seq.naechstes().abs() > 0.01 {
                break;
            }
            wartete += 1;
            assert!(
                wartete < 12_000,
                "nach dem Angleich blieb der Sequenzer 12 000 Frames stumm"
            );
        }
        // Ein Schritt sind 6 000 Frames. Wer den Merker nicht zuruecksetzt,
        // wartet einen ganzen davon.
        assert!(
            wartete < 3_000,
            "der erste Ton kam erst nach {wartete} Frames - ein Schritt sind 6 000,              der Merker wurde also nicht zurueckgesetzt"
        );
    }

    /// Ohne Tempo wird nichts geschoben, statt durch null zu teilen.
    #[test]
    fn ein_unmoegliches_tempo_schiebt_nichts() {
        let mut seq = Sequenzer::neu(0.0);
        let vorher = seq.sample;
        seq.phase_setzen(0.5);
        assert_eq!(seq.sample, vorher);
        assert_eq!(seq.phase(), 0.0);
    }

    // -- Belegung: welche Spur in welchem Platz vorkommt --------

    #[test]
    fn eine_leere_maschine_hat_keine_belegung() {
        let seq = Sequenzer::neu(48_000.0);
        assert_eq!(seq.belegung(), 0, "nichts gesetzt, nichts belegt");
    }

    #[test]
    fn jedes_bit_steht_an_seiner_stelle() {
        // Der Test, der die Arrangement-Ansicht traegt: Steht ein Bit an der
        // falschen Stelle, zeigt die Flaeche die Spur im falschen Takt - und
        // niemand kaeme darauf, warum.
        let mut seq = Sequenzer::neu(48_000.0);

        // Platz 0, Kick (Stimme 0) -> Bit 0
        seq.waehle_platz(0);
        seq.setze_schritt(Stimme::Kick, 0, true);
        assert_eq!(seq.belegung(), 1 << 0);

        // Platz 2, Bass (Stimme 3) -> Bit 2*Stimmen + 3
        seq.waehle_platz(2);
        seq.setze_schritt(Stimme::Bass, 5, true);
        let erwartet = (1u32 << 0) | (1u32 << (2 * STIMMEN + 3));
        assert_eq!(seq.belegung(), erwartet);

        // Der letzte Platz, die letzte Stimme - das oberste Bit.
        seq.waehle_platz(SLOTS - 1);
        seq.setze_schritt(Stimme::Bass, 15, true);
        assert!(
            seq.belegung() & (1 << ((SLOTS - 1) * STIMMEN + 3)) != 0,
            "das oberste Bit fehlt - passt die Belegung noch in 32 Bit?"
        );
    }

    #[test]
    fn ein_geleerter_platz_ist_wieder_frei() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(1);
        seq.setze_schritt(Stimme::Snare, 4, true);
        assert_ne!(seq.belegung(), 0);
        seq.setze_schritt(Stimme::Snare, 4, false);
        assert_eq!(
            seq.belegung(),
            0,
            "der letzte Schritt weg heisst: die Spur kommt nicht mehr vor"
        );
    }

    // -- Tonhöhe je Schritt -----------------------------------------------

    #[test]
    fn jeder_schritt_hat_von_anfang_an_eine_note() {
        // Keine Option, kein "null heisst Vorgabe": Ein Schritt ohne Note
        // waere ein Sonderfall im Callback.
        let seq = Sequenzer::neu(48_000.0);
        for n in seq.schritt_noten() {
            assert_eq!(n, 36, "C2 als Vorgabe, wie beim Bass selbst");
        }
    }

    #[test]
    fn der_regler_setzt_alle_schritte() {
        // Ein Regler, eine Tonhoehe.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bass_note(48);
        for n in seq.schritt_noten() {
            assert_eq!(n, 48, "alle Schritte folgen dem Regler");
        }
        assert_eq!(seq.bass_note(), 48, "und die Stimme auch");
    }

    #[test]
    fn ein_einzelner_schritt_laesst_sich_umstellen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bass_note(36);
        seq.setze_schritt_note(Stimme::Bass, 4, 43);
        let noten = seq.schritt_noten();
        assert_eq!(noten[4], 43, "der geaenderte Schritt");
        assert_eq!(noten[0], 36, "die uebrigen bleiben");
        assert_eq!(noten[15], 36);
    }

    #[test]
    fn noten_werden_in_den_bereich_geklemmt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt_note(Stimme::Bass, 0, 200);
        seq.setze_schritt_note(Stimme::Bass, 1, 0);
        let noten = seq.schritt_noten();
        assert!(noten[0] <= MAX_NOTE, "nach oben geklemmt: {}", noten[0]);
        assert!(noten[1] >= MIN_NOTE, "nach unten geklemmt: {}", noten[1]);
    }

    #[test]
    fn ein_schritt_ausserhalb_wird_ignoriert_statt_zu_stuerzen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt_note(Stimme::Bass, 999, 40);
        // Kein Absturz, und nichts veraendert.
        for n in seq.schritt_noten() {
            assert_eq!(n, 36);
        }
    }

    #[test]
    fn jede_stimme_hat_ihre_eigene_tonspur() {
        // Die Tonspuren duerfen sich dabei nicht ins Gehege kommen - eine Note auf der
        // Kick darf den Bass nicht mitziehen.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bass_note(36);
        seq.setze_schritt_note(Stimme::Kick, 0, 48);
        seq.setze_schritt_note(Stimme::Snare, 3, 24);

        assert_eq!(seq.schritt_noten_stimme(Stimme::Kick)[0], 48, "die Kick");
        assert_eq!(seq.schritt_noten_stimme(Stimme::Snare)[3], 24, "die Snare");
        assert_eq!(
            seq.schritt_noten_stimme(Stimme::HiHat)[0],
            36,
            "die HiHat blieb unberuehrt"
        );
        for (i, n) in seq.schritt_noten().iter().enumerate() {
            assert_eq!(*n, 36, "der Bass blieb flach, Schritt {i}");
        }
    }

    #[test]
    fn eine_note_auf_der_kick_aendert_ihren_gebauten_klang_nicht() {
        // Kontrolle: Kick, Snare und HiHat sind gebaut Geraeusche. Ihre Note gilt nur
        // unter einem Clip.
        let bauen = |note: u8| {
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_bpm(120.0);
            seq.setze_schritt(Stimme::Kick, 0, true);
            seq.setze_schritt_note(Stimme::Kick, 0, note);
            seq.starte();
            (0..2000).map(|_| seq.naechstes()).collect::<Vec<f32>>()
        };
        let tief = bauen(24);
        let hoch = bauen(60);
        assert_eq!(tief, hoch, "der gebaute Kick hoert nicht auf die Note");
        assert!(
            tief.iter().any(|x| x.abs() > 0.01),
            "und er klingt ueberhaupt"
        );
    }

    #[test]
    fn plaetze_haben_eigene_noten() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(0);
        seq.setze_schritt_note(Stimme::Bass, 0, 40);
        seq.waehle_platz(1);
        assert_eq!(seq.schritt_noten()[0], 36, "Platz 1 ist unberuehrt");
        seq.waehle_platz(0);
        assert_eq!(seq.schritt_noten()[0], 40, "Platz 0 hat seine Note noch");
    }

    #[test]
    fn die_note_des_schritts_erreicht_die_stimme() {
        // Der eigentliche Beleg: Was der Callback anschlaegt, ist die Note
        // dieses Schritts - nicht die zuletzt eingestellte.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.setze_bass_note(36);
        seq.setze_schritt(Stimme::Bass, 0, true);
        seq.setze_schritt(Stimme::Bass, 4, true);
        seq.setze_schritt_note(Stimme::Bass, 0, 36);
        seq.setze_schritt_note(Stimme::Bass, 4, 48); // eine Oktave hoeher
        seq.starte();

        // Bis kurz hinter den ersten Schritt.
        for _ in 0..100 {
            seq.naechstes();
        }
        assert_eq!(seq.bass_note(), 36, "Schritt 0 klingt auf C2");

        // Ein Schritt dauert 6000 Frames bei 120 BPM.
        for _ in 100..24_100 {
            seq.naechstes();
        }
        assert_eq!(seq.bass_note(), 48, "Schritt 4 klingt eine Oktave hoeher");
    }

    // -- Notenlänge und Anschlagstärke ------------------------------------

    #[test]
    fn jeder_schritt_hat_eine_laenge_und_eine_staerke() {
        let seq = Sequenzer::neu(48_000.0);
        for g in seq.schritt_gates() {
            assert_eq!(g, 1, "ein Sechzehntel - der gestossene Bass");
        }
        for stimme in Stimme::alle_bis(STIMMEN) {
            for v in seq.schritt_velocity(stimme) {
                assert_eq!(v, VELOCITY_VORGABE, "Platz nach oben UND nach unten");
            }
        }
    }

    #[test]
    fn laengen_werden_geklemmt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt_gate(0, 0);
        seq.setze_schritt_gate(1, 99);
        let g = seq.schritt_gates();
        assert_eq!(g[0], 1, "kuerzer als ein Sechzehntel gibt es nicht");
        assert_eq!(g[1], SCHRITTE as u8, "und laenger als ein Takt auch nicht");
    }

    #[test]
    fn staerken_werden_geklemmt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt_velocity(Stimme::Kick, 0, 0);
        seq.setze_schritt_velocity(Stimme::Kick, 1, 200);
        let v = seq.schritt_velocity(Stimme::Kick);
        assert_eq!(
            v[0], 1,
            "eine Null waere ein Schritt, der an ist und nicht klingt"
        );
        assert_eq!(v[1], 127, "nach oben bei 127");
    }

    #[test]
    fn stimmen_haben_eigene_staerken() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt_velocity(Stimme::Kick, 0, 30);
        assert_eq!(seq.schritt_velocity(Stimme::Kick)[0], 30);
        assert_eq!(
            seq.schritt_velocity(Stimme::Snare)[0],
            VELOCITY_VORGABE,
            "die Snare ist unberuehrt"
        );
    }

    #[test]
    fn eine_leise_kick_klingt_leiser() {
        // Der eigentliche Beleg: Die Zahl erreicht das Signal.
        let mut laut = Sequenzer::neu(48_000.0);
        laut.setze_bpm(120.0);
        laut.setze_schritt(Stimme::Kick, 0, true);
        laut.starte();
        let mut spitze_laut = 0.0f32;
        for _ in 0..2000 {
            spitze_laut = spitze_laut.max(laut.naechstes().abs());
        }

        let mut leise = Sequenzer::neu(48_000.0);
        leise.setze_bpm(120.0);
        leise.setze_schritt(Stimme::Kick, 0, true);
        leise.setze_schritt_velocity(Stimme::Kick, 0, 30);
        leise.starte();
        let mut spitze_leise = 0.0f32;
        for _ in 0..2000 {
            spitze_leise = spitze_leise.max(leise.naechstes().abs());
        }

        assert!(spitze_laut > 1e-4, "laut klingt ueberhaupt: {spitze_laut}");
        assert!(
            spitze_leise < spitze_laut * 0.6,
            "leise ({spitze_leise}) muss deutlich unter laut ({spitze_laut}) liegen"
        );
    }

    #[test]
    fn ein_langes_gate_haelt_den_bass_laenger() {
        // Kurzes Gate: Der Ton ist nach einem Sechzehntel im Ausklang.
        // Langes Gate: Er steht noch.
        let messe = |gate: u8| {
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_bpm(120.0);
            seq.setze_schritt(Stimme::Bass, 0, true);
            seq.setze_schritt_gate(0, gate);
            seq.starte();
            // Ein Sechzehntel bei 120 BPM sind 6000 Frames. Nach 9000 ist ein
            // Gate von 1 laengst losgelassen, eines von 4 noch nicht.
            let mut spitze = 0.0f32;
            for n in 0..12_000 {
                let wert = seq.naechstes();
                if n > 9_000 {
                    spitze = spitze.max(wert.abs());
                }
            }
            spitze
        };
        let kurz = messe(1);
        let lang = messe(4);
        assert!(
            lang > kurz,
            "ein Gate von vier Sechzehnteln muss laenger klingen als eines ({lang} gegen {kurz})"
        );
    }

    // -- Die Pattern-Kette ------------------------------------------------

    fn kick_bei(seq: &mut Sequenzer, frames: usize) -> Vec<usize> {
        let mut treffer = Vec::new();
        let mut vorher = 0.0f32;
        for n in 0..frames {
            let wert = seq.naechstes();
            // Ein Anschlag beginnt mit einem Sprung aus der Ruhe.
            if vorher.abs() < 1e-6 && wert.abs() > 1e-4 {
                treffer.push(n);
            }
            vorher = wert;
        }
        treffer
    }

    #[test]
    fn ohne_kette_laeuft_der_bearbeitete_platz() {
        // Ohne Kettenglied laeuft der bearbeitete Platz in Schleife.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt(Stimme::Kick, 0, true);
        assert_eq!(seq.klingender_platz(), 0);
        seq.waehle_platz(3);
        assert_eq!(
            seq.klingender_platz(),
            3,
            "ohne Kette klingt der bearbeitete"
        );
    }

    #[test]
    fn die_kette_waehlt_den_platz() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_kettenglied(0, 2, 1);
        seq.setze_kettenglied(1, 5, 1);
        seq.setze_ketten_laenge(2);
        assert_eq!(seq.klingender_platz(), 2, "erstes Glied");
        seq.waehle_platz(7);
        assert_eq!(
            seq.klingender_platz(),
            2,
            "der bearbeitete Platz aendert das nicht"
        );
    }

    #[test]
    fn die_kette_schaltet_am_taktende_weiter() {
        // Nach einem Takt muss die Kick verschwinden.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.waehle_platz(0);
        seq.setze_schritt(Stimme::Kick, 0, true);
        seq.waehle_platz(1);
        // Platz 1 bleibt leer.
        seq.setze_kettenglied(0, 0, 1);
        seq.setze_kettenglied(1, 1, 1);
        seq.setze_ketten_laenge(2);
        seq.starte();

        // Ein Takt bei 120 BPM = 16 Sechzehntel = 2 Sekunden = 96 000 Frames.
        //
        // `for n in 0..96_000` rendert nur bis 95 999 - der Wechsel faende erst danach
        // statt, und der Test saehe eine Kette, die stehenbleibt.
        let takt = 96_001;
        let erster = kick_bei(&mut seq, takt);
        assert!(!erster.is_empty(), "im ersten Takt schlaegt die Kick an");
        assert!(erster[0] < 100, "und zwar gleich am Anfang: {:?}", erster);

        let (glied, _) = seq.kettenstand();
        assert_eq!(glied, 1, "nach einem Takt steht die Kette auf Glied 1");
    }

    #[test]
    fn wiederholungen_werden_gezaehlt() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.setze_kettenglied(0, 0, 3);
        seq.setze_kettenglied(1, 1, 1);
        seq.setze_ketten_laenge(2);
        seq.starte();

        let takt = 96_001; // siehe oben: ein Frame mehr
        for erwartet in 1..3 {
            let _ = kick_bei(&mut seq, takt);
            let (glied, durchlauf) = seq.kettenstand();
            assert_eq!(glied, 0, "Glied 0 laeuft dreimal");
            assert_eq!(durchlauf, erwartet, "die {erwartet}. Wiederholung");
        }
        let _ = kick_bei(&mut seq, takt);
        assert_eq!(seq.kettenstand().0, 1, "danach das naechste Glied");
    }

    #[test]
    fn ein_glied_mit_null_wiederholungen_wird_uebersprungen() {
        // So laesst sich ein Teil stummschalten, ohne die Kette umzubauen.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.setze_kettenglied(0, 0, 1);
        seq.setze_kettenglied(1, 1, 0); // uebersprungen
        seq.setze_kettenglied(2, 2, 1);
        seq.setze_ketten_laenge(3);
        seq.starte();

        let _ = kick_bei(&mut seq, 96_001);
        assert_eq!(seq.kettenstand().0, 2, "Glied 1 wurde uebersprungen");
    }

    #[test]
    fn eine_kette_aus_lauter_nullen_dreht_sich_nicht_fest() {
        // Im Callback darf es keine unbegrenzte Schleife geben. Wenn jedes Glied auf 0
        // steht, muss `kette_weiter` trotzdem zurueckkommen.
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        for i in 0..4 {
            seq.setze_kettenglied(i, i as u8, 0);
        }
        seq.setze_ketten_laenge(4);
        seq.starte();
        // Wenn das haengt, laeuft der Test in den Timeout - genau darum geht es.
        let _ = kick_bei(&mut seq, 96_001 * 2);
    }

    #[test]
    fn start_setzt_die_kette_auf_den_anfang() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(120.0);
        seq.setze_kettenglied(0, 0, 1);
        seq.setze_kettenglied(1, 1, 1);
        seq.setze_ketten_laenge(2);
        seq.starte();
        let _ = kick_bei(&mut seq, 96_001);
        assert_eq!(seq.kettenstand().0, 1);

        seq.halte_an();
        seq.starte();
        assert_eq!(
            seq.kettenstand(),
            (0, 0),
            "Start faengt das Stueck von vorn an"
        );
    }

    #[test]
    fn die_laenge_holt_ein_verirrtes_glied_zurueck() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_kettenglied(0, 0, 1);
        seq.setze_kettenglied(1, 1, 1);
        seq.setze_kettenglied(2, 2, 1);
        seq.setze_ketten_laenge(3);
        seq.starte();
        let _ = kick_bei(&mut seq, 96_001 * 2);
        assert_eq!(seq.kettenstand().0, 2);

        // Kette kuerzen, waehrend Glied 2 laeuft.
        seq.setze_ketten_laenge(2);
        assert_eq!(seq.kettenstand().0, 0, "zurueck auf ein Glied, das es gibt");
    }

    #[test]
    fn plaetze_stoeren_einander_nicht() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(0);
        seq.setze_schritt(Stimme::Kick, 0, true);
        seq.waehle_platz(1);
        assert!(!seq.schritt(Stimme::Kick, 0), "Platz 1 ist leer");
        seq.setze_schritt(Stimme::Snare, 4, true);
        seq.waehle_platz(0);
        assert!(seq.schritt(Stimme::Kick, 0), "Platz 0 hat seine Kick noch");
        assert!(
            !seq.schritt(Stimme::Snare, 4),
            "und nicht die Snare von Platz 1"
        );
    }

    #[test]
    fn leeren_trifft_nur_den_bearbeiteten_platz() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(0);
        seq.setze_schritt(Stimme::Kick, 0, true);
        seq.waehle_platz(1);
        seq.setze_schritt(Stimme::Kick, 0, true);
        let bearbeitet = seq.bearbeiteter_platz();
        seq.leere_platz(bearbeitet);
        assert!(!seq.schritt(Stimme::Kick, 0), "Platz 1 ist leer");
        seq.waehle_platz(0);
        assert!(seq.schritt(Stimme::Kick, 0), "Platz 0 ist unberuehrt");
    }

    // -- Spuren ueber die Startzahl hinaus ---------------------------------

    /// Mehr Spuren, als der Sequenzer anlegt.
    #[test]
    fn nach_dem_tausch_gibt_es_mehr_spuren() {
        let mut seq = Sequenzer::neu(48_000.0);
        let zwoelf = Stimme::von_index(11);

        seq.setze_schritt(zwoelf, 0, true);
        assert!(!seq.schritt(zwoelf, 0), "Spur 12 gibt es vorher nicht");

        let zurueck = seq.tausche_spuren(Box::new(Spurspeicher::roh(16)));
        seq.setze_stimmen_zahl(16);

        assert_eq!(
            zurueck.spuren(),
            STARTSPUREN,
            "der ALTE Kasten faehrt zurueck"
        );
        seq.setze_schritt(zwoelf, 0, true);
        assert!(seq.schritt(zwoelf, 0), "Spur 12 gibt es jetzt");
        assert_eq!(seq.aktive_stimmen(), 16, "und sie laeuft mit");
    }

    /// Der Tausch traegt den lebenden Zustand hinueber, ohne Knackser.
    ///
    /// Ein frisch gebauter Speicher an der Stelle des alten waere ein Sprung von voller
    /// Amplitude auf null - genau der Klick, gegen den `clip.rs` und `Deck::pause`
    /// rampen.
    #[test]
    fn der_tausch_traegt_den_klang_ohne_sprung_hinueber() {
        /// Spitze und groesster Sprung zwischen zwei Samples in einem Fenster.
        fn miss(seq: &mut Sequenzer, frames: usize, ab: f32) -> (f32, f32) {
            let mut spitze = 0.0f32;
            let mut sprung = 0.0f32;
            let mut letzter = ab;
            for _ in 0..frames {
                let jetzt = seq.naechstes();
                spitze = spitze.max(jetzt.abs());
                sprung = sprung.max((jetzt - letzter).abs());
                letzter = jetzt;
            }
            (spitze, sprung)
        }

        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_klang(Stimme::Bass, Klangart::Pad);
        seq.spiele_note(Stimme::Bass, 48, 1.0);
        seq.starte();

        // Das Pad hat einen langsamen Anstieg - erst einschwingen lassen, dann messen.
        let _ = miss(&mut seq, 24_000, 0.0);
        let (spitze_vorher, sprung_vorher) = miss(&mut seq, 4_800, 0.0);

        // Ein Fenster und kein einzelner Sample.
        assert!(
            spitze_vorher > 0.05,
            "das Signal ist zu leise, um einen Sprung zu messen: {spitze_vorher}"
        );

        let letzter_vor_dem_tausch = seq.naechstes();
        let _ = seq.tausche_spuren(Box::new(Spurspeicher::roh(16)));
        let (spitze_nachher, sprung_ueber) = miss(&mut seq, 4_800, letzter_vor_dem_tausch);

        // Die Schwelle ist gemessen, nicht geraten. Ein Ton aendert sich von sich aus
        // je Sample; wie stark, sagt `sprung_vorher` fuer genau diesen Ton.
        assert!(
            sprung_ueber <= sprung_vorher * 2.0 + 1e-6,
            "der Tausch hat einen Sprung erzeugt: {sprung_ueber} gegen \
             natuerliche {sprung_vorher}"
        );
        assert!(
            spitze_nachher > spitze_vorher * 0.5,
            "der Ton ist beim Tausch verschwunden: {spitze_nachher} nach {spitze_vorher}"
        );
    }

    /// Ein kleinerer Kasten wird nicht genommen.
    ///
    /// Schrumpfen hiesse, lebende Spuren wegzuwerfen. Der Callback
    /// entscheidet das selbst, damit eine spaete oder doppelte Lieferung
    /// nichts kaputtmacht.
    #[test]
    fn ein_kleinerer_speicher_faehrt_unbenutzt_zurueck() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_schritt(Stimme::Kick, 0, true);

        let zurueck = seq.tausche_spuren(Box::new(Spurspeicher::roh(4)));
        assert_eq!(
            zurueck.spuren(),
            4,
            "der kleine Kasten kam unbenutzt zurueck"
        );
        assert!(
            seq.schritt(Stimme::Kick, 0),
            "und nichts ist verlorengegangen"
        );

        // Ebenso ein gleich grosser.
        let zurueck = seq.tausche_spuren(Box::new(Spurspeicher::roh(STARTSPUREN)));
        assert_eq!(zurueck.spuren(), STARTSPUREN);
        assert!(seq.schritt(Stimme::Kick, 0));
    }

    /// Ohne Tausch bleibt die Zahl, wo sie ist.
    ///
    /// Die Kontrolle zu allem oben: `setze_stimmen_zahl` alloziert nicht und kann
    /// deshalb nicht ueber den vorhandenen Platz hinaus.
    #[test]
    fn ohne_tausch_klemmt_die_stimmenzahl_am_vorhandenen_platz() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_stimmen_zahl(16);
        assert_eq!(
            seq.aktive_stimmen(),
            STARTSPUREN,
            "ohne groesseren Speicher bleibt es bei den angelegten Spuren"
        );
    }

    #[test]
    fn spur_siebzehn_bis_vierundsechzig_gibt_es_und_fuenfundsechzig_nicht() {
        assert_eq!(Stimme::von_index(16).index(), 16, "Spur 17");
        assert_eq!(Stimme::von_index(31).index(), 31, "Spur 32");
        assert_eq!(
            Stimme::von_index(MAX_STIMMEN).index(),
            MAX_STIMMEN - 1,
            "Spur 65 klemmt auf die letzte"
        );
        assert_eq!(Stimme::Frei(u8::MAX).index(), MAX_STIMMEN - 1);
        assert_eq!(Stimme::alle_bis(usize::MAX).count(), MAX_STIMMEN);
        assert_eq!(Spurspeicher::roh(MAX_STIMMEN + 1).spuren(), MAX_STIMMEN);

        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        let zurueck = seq.tausche_spuren(Box::new(Spurspeicher::roh(MAX_STIMMEN)));
        assert_eq!(
            zurueck.spuren(),
            STARTSPUREN,
            "der alte Kasten faehrt zurueck"
        );
        seq.setze_stimmen_zahl(MAX_STIMMEN as u8 + 1);
        assert_eq!(seq.aktive_stimmen(), MAX_STIMMEN, "65 bleibt bei 64");

        for nummer in [16usize, 17, 31, 32, 33, 63, 64] {
            let stimme = Stimme::von_index(nummer - 1);
            seq.setze_schritt(stimme, 3, true);
            assert!(seq.schritt(stimme, 3), "Spur {nummer} traegt ihren Schritt");
        }
        let letzte = Stimme::von_index(MAX_STIMMEN - 1);
        assert!(seq.setze_clip(letzte, Some(tonclip(4_800))).is_none());
        assert_eq!(seq.clip_maske(), 1u64 << 63, "Bit 63 ist die 64. Spur");
        assert_ne!(
            seq.belegung_plaetze()[0] & (1u64 << 63),
            0,
            "das Platzwort traegt Bit 63"
        );

        // Klingt nur, solange sie mitlaeuft: erst 63 Spuren (still), dann 64.
        // Die Spuren 16, 17 und 31 tragen keinen Klang (Vorgabe ab der
        // fuenften ist `Stumm`) und keinen Clip - sie stoeren die Messung nicht.
        nur_schritt_null(&mut seq, letzte);
        seq.setze_stimmen_zahl(MAX_STIMMEN as u8 - 1);
        seq.starte();
        let still = hoechster(&mut seq, 4_800);
        assert_eq!(still, 0.0, "die 64. Spur klingt, obwohl nur 63 laufen");
        // `starte` faengt nur aus dem Stand von vorn an.
        seq.halte_an();
        seq.setze_stimmen_zahl(MAX_STIMMEN as u8);
        seq.starte();
        let laut = hoechster(&mut seq, 4_800);
        assert!(laut > 0.05, "die 64. Spur klingt nicht: {laut}");
    }

    /// Leeren trifft den genannten Platz, nicht den bearbeiteten.
    ///
    /// Rot-Lauf: Wer in `leere_platz` `self.bearbeitet` statt `slot`
    /// schreibt, faellt hier — und nur hier, denn
    /// `leeren_trifft_nur_den_bearbeiteten_platz` bliebe gruen.
    #[test]
    fn leere_platz_trifft_den_genannten_und_keinen_anderen() {
        let mut seq = Sequenzer::neu(48_000.0);
        for platz in 0..SLOTS {
            seq.waehle_platz(platz);
            seq.setze_schritt(Stimme::Kick, 0, true);
        }
        // Bearbeitet wird 7 - geleert werden soll 3.
        seq.waehle_platz(7);
        seq.leere_platz(3);
        assert!(
            !seq.spur.muster[3][Stimme::Kick.index()][0],
            "Platz 3 ist leer"
        );
        assert!(
            seq.spur.muster[7][Stimme::Kick.index()][0],
            "der bearbeitete Platz 7 ist unberuehrt"
        );
        for platz in [0, 1, 2, 4, 5, 6] {
            assert!(
                seq.spur.muster[platz][Stimme::Kick.index()][0],
                "Platz {platz} ist unberuehrt"
            );
        }
        // Und ein Platz, den es nicht gibt, aendert nichts und stuerzt nicht.
        seq.leere_platz(999);
        assert!(
            seq.spur.muster[7][Stimme::Kick.index()][0],
            "999 hat nichts getan"
        );
    }

    /// Die Kopie nimmt alle sechs Felder mit, die ein Muster ausmachen.
    ///
    /// Rot-Lauf: Wer eine der sechs Zeilen in `kopiere_platz` weglaesst,
    /// faellt an genau ihrer Zusicherung. Kontrolle im selben Test: Platz 2
    /// ist danach unveraendert.
    #[test]
    fn kopiere_platz_nimmt_alles_mit_was_ein_muster_ausmacht() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(0);
        seq.setze_schritt(Stimme::Snare, 4, true);
        seq.setze_schritt_note(Stimme::Snare, 4, 55);
        seq.setze_schritt_gate(4, 3);
        seq.setze_schritt_velocity(Stimme::Snare, 4, 42);
        seq.setze_schritt_ratchet(Stimme::Snare, 4, 3);
        seq.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::BassFilter,
            von: 0.25,
            bis: 0.75,
            start: 2,
            laenge: 8,
        });

        // Der Bezug vor der Kopie, damit die Kontrolle etwas zu vergleichen hat.
        let vorher_zwei = seq.spur.muster[2].clone();
        seq.kopiere_platz(0, 5);

        assert!(seq.spur.muster[5][Stimme::Snare.index()][4], "die Schritte");
        assert_eq!(
            seq.spur.noten[5][Stimme::Snare.index()][4],
            55,
            "die Tonhoehe"
        );
        assert_eq!(seq.gates[5][4], 3, "die Notenlaenge");
        assert_eq!(
            seq.spur.velocity[5][Stimme::Snare.index()][4],
            42,
            "die Anschlagstaerke"
        );
        assert_eq!(
            seq.spur.ratchet[5][Stimme::Snare.index()][4],
            3,
            "die Ratsche"
        );
        assert!(seq.automation[5].an, "die Rampe ist an");
        assert_eq!(seq.automation[5].von, 0.25, "die Rampe faengt gleich an");
        assert_eq!(seq.automation[5].bis, 0.75, "und hoert gleich auf");
        assert_eq!(seq.automation[5].start, 2);
        assert_eq!(seq.automation[5].laenge, 8);

        // Kontrolle: ein unbeteiligter Platz hat sich nicht geruehrt, und
        // der bearbeitete steht immer noch auf 0.
        assert_eq!(seq.spur.muster[2], vorher_zwei, "Platz 2 ist unberuehrt");
        assert_eq!(seq.bearbeiteter_platz(), 0, "die Kopie waehlt nicht um");
    }

    /// Ein Sprung des Rampenwerts ist als Knackser zu hoeren; darum wird der Wert
    /// gefuehrt statt gesetzt.
    ///
    /// Ohne Kette ist der bearbeitete Platz zugleich der klingende.
    #[test]
    fn die_rampe_springt_nicht_mehr() {
        fn rampe(wert: f32) -> Automation {
            Automation {
                an: true,
                ziel: AutoZiel::Lautstaerke,
                von: wert,
                bis: wert,
                start: 0,
                laenge: SCHRITTE as u8,
            }
        }
        // Eine laufende Maschine, deren Rampe unten steht — und zwar fertig unten.
        fn laufend() -> Sequenzer {
            let mut s = Sequenzer::neu(48_000.0);
            s.waehle_platz(0);
            s.setze_automation(rampe(0.0));
            s.starte();
            for _ in 0..4_800 {
                let _ = s.naechstes();
            }
            s
        }
        /// Groesster Schritt je Sample und die zurueckgelegte Hoehe.
        fn beobachte(s: &mut Sequenzer, frames: usize) -> (f32, f32) {
            let start = s.auto_gain.wert();
            let mut vor = start;
            let mut groesster = 0.0f32;
            for _ in 0..frames {
                let _ = s.naechstes();
                let jetzt = s.auto_gain.wert();
                groesster = groesster.max((jetzt - vor).abs());
                vor = jetzt;
            }
            (groesster, (vor - start).abs())
        }

        let mut alt = laufend();
        alt.setze_automation(rampe(1.0));
        let (schritt_alt, hoehe_alt) = beobachte(&mut alt, 48_000 / 10);

        // (2) Der zweite Weg: dieselbe Rampe liegt auf Platz 1 und wird auf
        // den klingenden Platz 0 kopiert.
        let mut neu = Sequenzer::neu(48_000.0);
        neu.waehle_platz(1);
        neu.setze_automation(rampe(1.0));
        neu.waehle_platz(0);
        neu.setze_automation(rampe(0.0));
        neu.starte();
        for _ in 0..4_800 {
            let _ = neu.naechstes();
        }
        neu.kopiere_platz(1, 0);
        let (schritt_neu, hoehe_neu) = beobachte(&mut neu, 48_000 / 10);

        println!(
            "Rampenwechsel unter laufendem Muster: groesster Schritt je Sample Rampengriff {schritt_alt:.5} | Kopie {schritt_neu:.5} (ohne Glaettung waeren es 1,0 in einem Kontrolltakt); zurueckgelegte Hoehe {hoehe_alt:.4} bzw. {hoehe_neu:.4}"
        );

        // Die Kontrolle zuerst: Ohne sie belegte eine kleine Zahl auch
        // dann „kein Sprung", wenn sich gar nichts bewegt haette.
        assert!(
            hoehe_alt > 0.9 && hoehe_neu > 0.9,
            "die Rampe kommt gar nicht an: {hoehe_alt} / {hoehe_neu}"
        );
        // Und die Zusicherung: ein Prozent je Sample ist bei 48 kHz ein
        // Uebergang von rund zehn Millisekunden — kein Knackser mehr.
        assert!(
            schritt_alt < 0.01 && schritt_neu < 0.01,
            "die Rampe springt noch: {schritt_alt} / {schritt_neu}"
        );
        // Beide Wege schieben weiter denselben Wert in denselben Takt.
        assert!(
            (schritt_neu - schritt_alt).abs() < 1e-6,
            "die Kopie laeuft anders als der Rampengriff: {schritt_neu} gegen {schritt_alt}"
        );
    }

    /// Was ein Sequenzer wiegt.
    ///
    /// Gezaehlt wird vom Allokator, nicht von Hand. Eine Summe ueber die neunzehn
    /// `Box<[T]>` waere eine Summe der Felder, an die man gedacht hat; die Ringpuffer des
    /// Echos, die Kaemme des Halls und die Verzoegerungsleitungen haengen tiefer.
    #[test]
    fn was_ein_sequenzer_wiegt() {
        use crate::haufenzaehler;

        let miss = |spuren: usize| {
            haufenzaehler::nullen();
            let seq = Sequenzer::neu_mit_spuren(spuren, 48_000.0);
            let bytes = haufenzaehler::gezaehlt();
            let rufe = haufenzaehler::rufe();
            // Gebraucht, sonst darf der Uebersetzer den Aufbau wegwerfen.
            assert_eq!(seq.spur.spuren(), spuren);
            drop(seq);
            (bytes, rufe)
        };

        // Einmal warmlaufen.
        let _ = miss(STARTSPUREN);
        let (h8, r8) = miss(STARTSPUREN);
        let (h16, r16) = miss(MAX_STIMMEN);
        let struktur = size_of::<Sequenzer>();

        // Und woher es kommt.
        haufenzaehler::nullen();
        let fx = StimmenFx::neu(48_000.0);
        let h_fx = haufenzaehler::gezaehlt();
        drop(fx);
        haufenzaehler::nullen();
        let sp = Spurspeicher::neu(STARTSPUREN, 48_000.0);
        let h_spur = haufenzaehler::gezaehlt();
        drop(sp);

        println!(
            "Was ein Sequenzer wiegt: Struktur {struktur} Byte | \
             Haufen bei {STARTSPUREN} Spuren {:.1} kB in {r8} Anforderungen | \
             bei {MAX_STIMMEN} Spuren {:.1} kB in {r16} Anforderungen | \
             je Spur {:.1} kB | sechzehn Decks mit {MAX_STIMMEN} Spuren {:.2} MB\n  \
             davon bei {STARTSPUREN} Spuren: Effektpaar {:.1} kB, Spurspeicher {:.1} kB, \
             Rest {:.1} kB",
            h8 as f64 / 1024.0,
            h16 as f64 / 1024.0,
            (h16 - h8) as f64 / (MAX_STIMMEN - STARTSPUREN) as f64 / 1024.0,
            h16 as f64 * 16.0 / (1024.0 * 1024.0),
            h_fx as f64 / 1024.0,
            h_spur as f64 / 1024.0,
            (h8 - h_fx - h_spur) as f64 / 1024.0,
        );

        // Die Kontrollen. Ohne sie belegte die Zahl oben nur, dass eine
        // Funktion gelaufen ist.
        assert!(h8 > 0 && r8 > 0, "der Zaehler hat nichts gesehen");
        assert!(
            h16 > h8,
            "sechzehn Spuren wiegen nicht mehr als acht: {h16} gegen {h8}"
        );
        // Die Verzoegerungsleitung allein sind 64 KiB je Spur; acht zusaetzliche Spuren
        // koennen also nicht unter 512 KiB kosten.
        assert!(
            h16 - h8 >= 8 * PLUCK_LEITUNG as u64 * 4,
            "acht Spuren mehr kosten nur {} Byte - die Pluck-Leitungen fehlen",
            h16 - h8
        );
    }

    /// `auto_gain` wird gefuehrt statt gesetzt und laeuft nach `halte_an` noch ein paar
    /// Millisekunden weiter. Sagte `ruht()` in dieser Zeit „ja", stiege
    /// `Mixer::alles_ruht` mit `aus.fill(0.0)` aus, bevor `naechstes` ueberhaupt
    /// gerufen wird — und der Glaetter froere ein.
    ///
    /// Gemessen wird beides: dass er waehrend der Bewegung nicht ruht, und dass er
    /// danach wieder ruht.
    #[test]
    fn eine_laufende_rampe_haelt_den_sequenzer_wach() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(0);
        seq.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::Lautstaerke,
            von: 0.0,
            bis: 0.0,
            start: 0,
            laenge: SCHRITTE as u8,
        });
        seq.starte();
        // Ein Kontrolltakt reicht, damit das Ziel steht und der Glaetter
        // losgelaufen ist — angekommen ist er nach 64 Samples noch lange
        // nicht (die Zeitkonstante sind zwei Takte).
        for _ in 0..(AUTO_INTERVALL + 1) {
            let _ = seq.naechstes();
        }
        seq.halte_an();

        let unterwegs = seq.auto_gain.wert();
        // Kontrolle zuerst: Er muss wirklich mittendrin sein, sonst
        // belegte das `!ruht()` unten gar nichts.
        assert!(
            unterwegs > 0.05 && unterwegs < 0.95,
            "der Glaetter ist nicht unterwegs, sondern bei {unterwegs}"
        );
        assert!(
            !seq.ruht(),
            "der Sequenzer meldet Ruhe, waehrend die Rampe bei {unterwegs} laeuft"
        );

        // Und er findet wieder Ruhe — sonst waere die Zeile oben eine
        // Bremse, die nie wieder loslaesst.
        for _ in 0..4_800 {
            let _ = seq.naechstes();
        }
        assert!(
            seq.ruht(),
            "der Sequenzer findet keine Ruhe mehr: auto_gain bei {}",
            seq.auto_gain.wert()
        );
    }

    /// Der Unterschied ist gewollt und hat einen Grund: Der Filterfaktor wird nur
    /// im Kontrolltakt an die Klaenge gelegt, weil jede Neuberechnung ein `tan()`
    /// kostet. Feiner geht es nicht, also ist der erste Takt so gross, wie die
    /// Zeitkonstante ihn laesst. Gemessen wird in Oktaven, denn das ist die
    /// Einheit, in der der Sweep gehoert wird.
    #[test]
    fn der_filtersweep_springt_nicht_mehr() {
        fn sweep(wert: f32) -> Automation {
            Automation {
                an: true,
                ziel: AutoZiel::BassFilter,
                von: wert,
                bis: wert,
                start: 0,
                laenge: SCHRITTE as u8,
            }
        }
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(0);
        seq.setze_automation(sweep(1.0));
        seq.starte();
        for _ in 0..4_800 {
            let _ = seq.naechstes();
        }
        let oben = seq.auto_filter_log2.wert();

        seq.setze_automation(sweep(0.0));
        let mut vor = oben;
        let mut groesster = 0.0f32;
        for k in 0..4_800 {
            let _ = seq.naechstes();
            if (k as u64).is_multiple_of(AUTO_INTERVALL) {
                let jetzt = seq.auto_filter_log2.wert();
                groesster = groesster.max((jetzt - vor).abs());
                vor = jetzt;
            }
        }
        let unten = seq.auto_filter_log2.wert();
        let spanne = (oben - unten).abs();

        println!(
            "Filtersweep-Wechsel unter laufendem Muster: groesster Schritt je Kontrolltakt {groesster:.3} Oktaven (ohne Glaettung waere es die ganze Spanne von {spanne:.2} Oktaven in einem Takt)"
        );

        // Kontrolle zuerst: Der Sweep muss die Spanne ueberhaupt gefahren
        // sein, sonst belegte ein kleiner Schritt nur Stillstand.
        assert!(
            spanne > 4.9,
            "der Sweep hat die Spanne nicht gefahren: {spanne} Oktaven"
        );
        assert!(
            groesster < 0.45 * spanne,
            "der Filtersweep springt noch fast die ganze Spanne: {groesster} von {spanne}"
        );
    }

    /// Die Zeitkonstante der Glaettung ist ein Kompromiss, und diese Seite
    /// des Kompromisses ist die gefaehrliche: Eine zu traege Glaettung
    /// veraendert den Klang einer bestehenden Sache. Die kuerzeste Rampe,
    /// die das Format zulaesst, ist ein Schritt bei [`MAX_BPM`] — bei
    /// 220 BPM sind das 68,2 ms.
    ///
    /// Gemessen wird die groesste Abweichung von der idealen Geraden, in Prozent der
    /// Rampenhoehe.
    #[test]
    fn die_schnellste_rampe_bleibt_unangetastet() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(MAX_BPM);
        seq.waehle_platz(0);
        seq.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::Lautstaerke,
            von: 1.0,
            bis: 0.0,
            start: 0,
            laenge: 1,
        });
        seq.starte();

        let spss = seq.samples_pro_schritt();
        let dauer = spss.round() as usize;
        let mut groesste = 0.0f32;
        for i in 0..dauer {
            let _ = seq.naechstes();
            // Der ideale Wert an dieser Stelle: eine Gerade von 1 nach 0.
            let ideal = (1.0 - i as f64 / spss) as f32;
            groesste = groesste.max((seq.auto_gain.wert() - ideal).abs());
        }

        // Ein Kontrolltakt, ausgedrueckt in Rampenhoehe.
        let ein_takt = AUTO_INTERVALL as f32 / spss as f32;
        println!(
            "Schnellste erlaubte Rampe (ein Schritt bei {MAX_BPM} BPM = {:.1} ms): \
             groesste Abweichung von der Geraden {:.2} % der Hoehe; \
             ein Kontrolltakt sind {:.2} %, die Zeitkonstante {AUTO_TAU_TAKTE} davon",
            spss / 48.0,
            groesste * 100.0,
            ein_takt * 100.0,
        );

        // Die Kontrolle: Ohne sie belegte eine kleine Abweichung auch
        // dann „unangetastet", wenn die Rampe gar nicht gelaufen waere.
        assert!(
            seq.auto_gain.wert() < 0.1,
            "die Rampe ist nicht unten angekommen: {}",
            seq.auto_gain.wert()
        );
        // Die Schranke: Zeitkonstante plus ein Takt Stufung. Mehr als der
        // Verzug, den die Theorie vorgibt, darf nicht dazukommen.
        assert!(
            groesste < (AUTO_TAU_TAKTE + 1.0) * ein_takt,
            "die Glaettung verbiegt die schnellste Rampe: {groesste} gegen {}",
            (AUTO_TAU_TAKTE + 1.0) * ein_takt
        );
    }

    #[test]
    fn kopiere_platz_weist_unsinn_ab_statt_zu_stuerzen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(1);
        seq.setze_schritt(Stimme::Kick, 0, true);
        let vorher = seq.spur.muster.clone();

        seq.kopiere_platz(1, 1);
        assert_eq!(
            seq.spur.muster, vorher,
            "auf sich selbst kopiert bleibt gleich"
        );
        seq.kopiere_platz(1, 999);
        assert_eq!(seq.spur.muster, vorher, "Ziel ausserhalb tut nichts");
        seq.kopiere_platz(999, 1);
        assert_eq!(seq.spur.muster, vorher, "Quelle ausserhalb tut nichts");
    }

    #[test]
    fn unsinnige_plaetze_werden_geklemmt_statt_zu_stuerzen() {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.waehle_platz(999);
        assert_eq!(seq.bearbeiteter_platz(), 0, "unveraendert statt Absturz");
        seq.setze_kettenglied(999, 99, 1);
        seq.setze_ketten_laenge(999);
        assert!(
            seq.klingender_platz() < SLOTS,
            "der Platz bleibt im Bereich"
        );
    }

    const FS: f32 = 48_000.0;

    fn rendere(s: &mut Sequenzer, n: usize) -> Vec<f32> {
        (0..n).map(|_| s.naechstes()).collect()
    }

    /// Direkter als der Umweg über das Audiosignal: Bei schnellen Tempi
    /// überlappen sich die Kicks — ein Kick klingt 550 ms nach, bei 240 BPM
    /// liegen nur 250 ms zwischen zwei Schlägen. Die Hüllkurve fällt dann nie
    /// zwischen zwei Anschlägen ab, und jede Messung am Signal zählt falsch.
    fn schrittwechsel(s: &mut Sequenzer, n: usize) -> Vec<u64> {
        let mut wechsel = Vec::new();
        let mut vorher = s.schrittindex(s.sample);
        for _ in 0..n {
            let jetzt = s.schrittindex(s.sample);
            if jetzt != vorher {
                wechsel.push(s.sample);
                vorher = jetzt;
            }
            let _ = s.naechstes();
        }
        wechsel
    }

    /// Findet die Sample-Positionen der Anschläge.
    ///
    /// Gemessen wird die Hüllkurve, nicht das rohe Signal: Ein Kick ist ein 50-Hz-Sinus
    /// und geht in jeder Halbwelle durch null. Wer auf das rohe Signal schaut, zählt
    /// jeden Nulldurchgang als eigenen Anschlag.
    fn anschlaege(werte: &[f32], schwelle: f32) -> Vec<usize> {
        // Gleitender Spitzenwert über 512 Samples (rund 11 ms) — länger als
        // eine Halbwelle bei 50 Hz (10 ms), aber kürzer als jeder Abstand
        // zwischen zwei Schritten.
        const FENSTER: usize = 512;
        let mut treffer = Vec::new();
        let mut war_leise = true;
        let mut i = 0;
        while i + FENSTER <= werte.len() {
            let spitze = werte[i..i + FENSTER]
                .iter()
                .fold(0.0f32, |m, &x| m.max(x.abs()));
            if spitze > schwelle {
                if war_leise {
                    treffer.push(i);
                }
                war_leise = false;
            } else if spitze < schwelle * 0.3 {
                war_leise = true;
            }
            i += FENSTER / 4;
        }
        treffer
    }

    #[test]
    fn leeres_muster_bleibt_still() {
        let mut s = Sequenzer::neu(FS);
        s.starte();
        let werte = rendere(&mut s, 48_000);
        assert!(werte.iter().all(|&x| x == 0.0), "leeres Muster klang");
    }

    #[test]
    fn angehaltener_sequenzer_bleibt_still() {
        let mut s = Sequenzer::neu(FS);
        s.setze_schritt(Stimme::Kick, 0, true);
        let werte = rendere(&mut s, 48_000);
        assert!(werte.iter().all(|&x| x == 0.0));
    }

    #[test]
    fn kick_auf_jedem_viertel_trifft_das_tempo() {
        // Bei 120 BPM ist ein Sechzehntel 6000 Samples bei 48 kHz.
        let mut s = Sequenzer::neu(FS);
        s.setze_bpm(120.0);
        s.setze_schritt(Stimme::Kick, 0, true);
        s.starte();
        let wechsel = schrittwechsel(&mut s, 48_000 * 2);
        assert!(wechsel.len() >= 15, "nur {} Wechsel", wechsel.len());
        for paar in wechsel.windows(2) {
            let abstand = paar[1] - paar[0];
            assert_eq!(abstand, 6_000, "Sechzehntel dauerte {abstand} Samples");
        }
    }

    #[test]
    fn ein_einzelner_kick_klingt_hoerbar() {
        // Die Kontrolle am echten Signal — bei einem Tempo, bei dem sich
        // nichts überlappt.
        let mut s = Sequenzer::neu(FS);
        s.setze_bpm(60.0);
        s.setze_schritt(Stimme::Kick, 0, true);
        s.starte();
        let werte = rendere(&mut s, 48_000);
        let treffer = anschlaege(&werte, 0.05);
        assert_eq!(treffer.len(), 1, "erwartet genau ein Anschlag: {treffer:?}");
        assert!(treffer[0] < 600, "der Schlag kam zu spät: {}", treffer[0]);
    }

    #[test]
    fn das_raster_driftet_ueber_minuten_nicht() {
        // Der eigentliche Grund für die absolute Rechnung: Bei 128 BPM und
        // 44,1 kHz ist ein Sechzehntel 5167,96875 Samples — nie ganzzahlig.
        // Wer den Rest aufaddiert, driftet.
        let mut s = Sequenzer::neu(44_100.0);
        s.setze_bpm(128.0);
        s.starte();

        let laenge = 44_100.0 * 60.0 / (128.0 * 4.0);
        // Fünf Minuten.
        let wechsel = schrittwechsel(&mut s, (44_100.0 * 300.0) as usize);
        assert!(wechsel.len() > 1_000, "nur {} Wechsel", wechsel.len());

        // Jeder Wechsel muss innerhalb eines Samples am Sollpunkt liegen.
        let mut groesster = 0.0f64;
        for (i, &sample) in wechsel.iter().enumerate() {
            let soll = (i + 1) as f64 * laenge;
            groesster = groesster.max((sample as f64 - soll).abs());
        }
        assert!(
            groesster <= 1.0,
            "nach fünf Minuten {groesster:.2} Samples daneben"
        );
    }

    #[test]
    fn tempowechsel_wirkt_sofort() {
        let mut s = Sequenzer::neu(FS);
        s.setze_bpm(120.0);
        s.starte();
        let _ = schrittwechsel(&mut s, 24_000);

        // 200 BPM, nicht 240: der Sequenzer klemmt bei MAX_BPM = 220, und
        // ein Test, der über die Grenze greift, misst die Klemmung statt den
        // Tempowechsel. Bei 200 BPM ist ein Sechzehntel 3600 Samples.
        s.setze_bpm(200.0);
        assert_eq!(s.bpm(), 200.0, "das Tempo wurde geklemmt");
        let wechsel = schrittwechsel(&mut s, 48_000);
        let abstaende: Vec<u64> = wechsel.windows(2).map(|p| p[1] - p[0]).collect();
        assert!(!abstaende.is_empty(), "keine Wechsel nach dem Tempowechsel");
        // Der allererste Abstand kann kürzer sein — der Index springt beim
        // Umschalten. Alle folgenden müssen stimmen.
        for &a in abstaende.iter().skip(1) {
            assert_eq!(a, 3_600, "Sechzehntel dauerte {a} statt 3600 Samples");
        }
    }

    #[test]
    fn krumme_schrittlaengen_bleiben_im_raster() {
        // Bei 220 BPM sind es 3272,7 Samples je Sechzehntel — nie ganzzahlig.
        // Die Abstände dürfen deshalb um genau ein Sample schwanken, aber
        // sich nicht aufsummieren.
        let mut s = Sequenzer::neu(FS);
        s.setze_bpm(220.0);
        s.starte();
        let laenge = 60.0 * 48_000.0 / (220.0 * 4.0);
        let wechsel = schrittwechsel(&mut s, 48_000 * 10);
        for (i, &sample) in wechsel.iter().enumerate() {
            let soll = (i + 1) as f64 * laenge;
            assert!(
                (sample as f64 - soll).abs() <= 1.0,
                "Wechsel {i} bei {sample}, erwartet {soll:.2}"
            );
        }
    }

    #[test]
    fn tempo_und_schritte_werden_geklemmt() {
        let mut s = Sequenzer::neu(FS);
        for bpm in [0.0, -50.0, 9999.0, f64::NAN] {
            s.setze_bpm(bpm);
            assert!(
                (MIN_BPM..=MAX_BPM).contains(&s.bpm()),
                "bei {bpm}: {}",
                s.bpm()
            );
        }
        // Ein Schritt ausserhalb des Musters wird still verworfen.
        s.setze_schritt(Stimme::Kick, 99, true);
        assert!(!s.schritt(Stimme::Kick, 99));
    }

    #[test]
    fn stimmen_klingen_nach_dem_anhalten_aus() {
        let mut s = Sequenzer::neu(FS);
        s.setze_schritt(Stimme::Kick, 0, true);
        s.starte();
        let _ = rendere(&mut s, 100);
        s.halte_an();
        // Direkt nach dem Anhalten muss noch etwas kommen, sonst reisst es ab.
        let nachklang = rendere(&mut s, 1_000);
        assert!(
            nachklang.iter().any(|&x| x.abs() > 0.01),
            "der letzte Schlag wurde abgeschnitten"
        );
        assert!(!s.ruht(), "klingt noch aus");

        let _ = rendere(&mut s, (FS * 3.0) as usize);
        assert!(s.ruht(), "nach drei Sekunden muss Ruhe sein");
    }

    #[test]
    fn neustart_beginnt_wieder_bei_schritt_eins() {
        let mut s = Sequenzer::neu(FS);
        s.setze_bpm(120.0);
        s.setze_schritt(Stimme::Kick, 0, true);
        s.starte();
        let _ = rendere(&mut s, 30_000);
        s.halte_an();
        let _ = rendere(&mut s, (FS * 2.0) as usize);
        s.starte();
        assert_eq!(s.aktueller_schritt(), 0, "muss wieder bei Schritt 1 stehen");
    }

    #[test]
    fn muster_laesst_sich_lesen_und_leeren() {
        let mut s = Sequenzer::neu(FS);
        s.setze_schritt(Stimme::Snare, 4, true);
        s.setze_schritt(Stimme::Snare, 12, true);
        let m = s.muster(Stimme::Snare);
        assert!(m[4] && m[12]);
        assert_eq!(m.iter().filter(|&&x| x).count(), 2);
        let bearbeitet = s.bearbeiteter_platz();
        s.leere_platz(bearbeitet);
        assert!(s.muster(Stimme::Snare).iter().all(|&x| !x));
    }

    #[test]
    fn stimmindizes_sind_lueckenlos() {
        for (i, st) in Stimme::alle_bis(STIMMEN).enumerate() {
            assert_eq!(st.index(), i);
        }
    }

    #[test]
    fn ein_voller_beat_uebersteuert_nicht() {
        // Alle drei Stimmen auf jedem Schritt — das dichteste Muster.
        let mut s = Sequenzer::neu(FS);
        s.setze_bpm(174.0);
        for schritt in 0..SCHRITTE {
            for stimme in Stimme::alle_bis(STIMMEN) {
                s.setze_schritt(stimme, schritt, true);
            }
        }
        s.starte();
        let werte = rendere(&mut s, 48_000 * 3);
        let spitze = werte.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(spitze <= 1.0, "übersteuert mit {spitze}");
    }

    // -- Automation: die Zwei-Punkt-Rampe ---------------------------------

    /// Die Formel, ohne Audio drumherum: `wert(t) = von + (bis − von) · clamp((t −
    /// start) / laenge, 0, 1)`.
    fn rampe(a: &Automation, t: f32) -> f32 {
        let x = ((t - f32::from(a.start)) / f32::from(a.laenge)).clamp(0.0, 1.0);
        a.von + (a.bis - a.von) * x
    }

    #[test]
    fn die_rampe_klemmt_an_beiden_enden() {
        let a = Automation {
            an: true,
            ziel: AutoZiel::Lautstaerke,
            von: 0.0,
            bis: 1.0,
            start: 4,
            laenge: 8,
        };
        // Vor dem Anfang: der Startwert, nicht etwas Negatives.
        assert_eq!(rampe(&a, 0.0), 0.0);
        assert_eq!(rampe(&a, 4.0), 0.0);
        // Mittendrin: die Hälfte.
        assert!((rampe(&a, 8.0) - 0.5).abs() < 1e-6);
        // Am Ende und darüber hinaus.
        assert_eq!(rampe(&a, 12.0), 1.0);
        assert_eq!(rampe(&a, 15.9), 1.0);
    }

    #[test]
    fn eine_rampe_darf_auch_fallen() {
        // von > bis ist kein Sonderfall, sondern der Abfall.
        let a = Automation {
            an: true,
            ziel: AutoZiel::BassFilter,
            von: 1.0,
            bis: 0.0,
            start: 0,
            laenge: 16,
        };
        assert_eq!(rampe(&a, 0.0), 1.0);
        assert!((rampe(&a, 8.0) - 0.5).abs() < 1e-6);
        assert_eq!(rampe(&a, 16.0), 0.0);
    }

    #[test]
    fn ohne_automation_klingt_es_wie_vorher() {
        let mut ohne = Sequenzer::neu(48_000.0);
        let mut mit = Sequenzer::neu(48_000.0);
        for s in [&mut ohne, &mut mit] {
            s.setze_schritt(Stimme::Kick, 0, true);
            s.setze_schritt(Stimme::Bass, 4, true);
            s.starte();
        }
        mit.setze_automation(Automation {
            an: false,
            ziel: AutoZiel::Lautstaerke,
            von: 0.0,
            bis: 1.0,
            start: 0,
            laenge: 16,
        });
        let a = rendere(&mut ohne, 48_000);
        let b = rendere(&mut mit, 48_000);
        assert_eq!(a, b, "eine ausgeschaltete Rampe darf nichts aendern");
    }

    #[test]
    fn eine_lautstaerkerampe_wird_lauter() {
        let mut s = Sequenzer::neu(48_000.0);
        for n in 0..SCHRITTE {
            s.setze_schritt(Stimme::HiHat, n, true);
        }
        s.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::Lautstaerke,
            von: 0.0,
            bis: 1.0,
            start: 0,
            laenge: SCHRITTE as u8,
        });
        s.starte();
        // Ein Takt bei 128 BPM: 16 Sechzehntel a 60/(128*4) s.
        let takt = (48_000.0 * 60.0 / (128.0 * 4.0) * 16.0) as usize;
        let werte = rendere(&mut s, takt);
        let erste: f32 = werte[..takt / 2].iter().map(|x| x.abs()).sum();
        let zweite: f32 = werte[takt / 2..].iter().map(|x| x.abs()).sum();
        assert!(
            zweite > erste * 2.0,
            "die zweite Takthaelfte muss deutlich lauter sein: {erste} gegen {zweite}"
        );
    }

    #[test]
    fn eine_ausgeschaltete_rampe_stellt_den_filter_zurueck() {
        // Die harte Aussage, ohne Schwelle. Ohne das Zuruecksetzen bliebe der letzte
        // Rampenwert im Filter stehen.
        let bauen = || {
            let mut s = Sequenzer::neu(48_000.0);
            for n in 0..SCHRITTE {
                s.setze_schritt(Stimme::Bass, n, true);
            }
            s
        };

        let mut ohne = bauen();
        let mut mit = bauen();
        mit.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::BassFilter,
            von: 0.0,
            bis: 0.0,
            start: 0,
            laenge: SCHRITTE as u8,
        });
        ohne.starte();
        mit.starte();

        // Beide laufen gleich lang. Bei `mit` wirkt in den ersten 4800
        // Samples die Rampe, danach wird sie abgeschaltet - ab da muessen
        // beide dasselbe tun, weil derselbe Sample-Zaehler dieselben Schritte
        // ausloest.
        let _ = rendere(&mut ohne, 4_800);
        let _ = rendere(&mut mit, 4_800);
        mit.setze_automation(Automation {
            an: false,
            ..Automation::default()
        });
        let _ = rendere(&mut ohne, 2_400);
        let _ = rendere(&mut mit, 2_400);

        let a = rendere(&mut ohne, 24_000);
        let b = rendere(&mut mit, 24_000);
        let groesster: f32 = a
            .iter()
            .zip(&b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(
            groesster < 1e-6,
            "nach dem Abschalten muss es klingen wie ohne Rampe, Abstand {groesster}"
        );
    }

    #[test]
    fn der_filtersweep_oeffnet_den_klang() {
        // Gemessen wird der HOCHANTEIL, nicht die Lautstaerke: Ein Tiefpass mit Resonanz
        // (Q = 1,4) kann bei tiefer Grenzfrequenz sogar lauter sein als bei hoher. Die
        // mittlere Absolutdifferenz benachbarter Samples ist ein grober Hochpass und sagt,
        // wie kantig das Signal ist.
        let helligkeit = |v: &[f32]| -> f32 {
            let kanten: f32 = v.windows(2).map(|p| (p[1] - p[0]).abs()).sum();
            let pegel: f32 = v.iter().map(|x| x.abs()).sum::<f32>().max(1e-9);
            kanten / pegel
        };
        let messe = |wert: f32| {
            let mut s = Sequenzer::neu(48_000.0);
            for n in 0..SCHRITTE {
                s.setze_schritt(Stimme::Bass, n, true);
            }
            s.setze_automation(Automation {
                an: true,
                ziel: AutoZiel::BassFilter,
                von: wert,
                bis: wert,
                start: 0,
                laenge: SCHRITTE as u8,
            });
            s.starte();
            helligkeit(&rendere(&mut s, 24_000))
        };
        let zu = messe(0.0);
        let auf = messe(1.0);
        // Die Schranke ist gemessen, nicht gewuenscht: Bei C2 ueber eine halbe Sekunde bei
        // 48 kHz stehen 0,0089 (ganz zu) gegen 0,0151 (ganz auf), am Bass allein 0,0089 /
        // 0,0135 / 0,0150 fuer die Faktoren 0,25 / 1,0 / 8,0. Die Kennzahl bildet den
        // Sweep nur grob ab - ein Filter von 98 auf 3138 Hz klingt deutlicher, als diese
        // eine Zahl sagt.
        assert!(
            auf > zu * 1.4,
            "ganz offen muss hoerbar kantiger klingen als ganz zu: {zu} gegen {auf}"
        );
    }
    #[test]
    fn die_rampe_gehoert_dem_muster_nicht_dem_geraet() {
        // Wer den Platz wechselt, bekommt die Rampe des neuen Platzes.
        let mut s = Sequenzer::neu(48_000.0);
        s.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::Lautstaerke,
            von: 0.2,
            bis: 0.9,
            start: 0,
            laenge: 8,
        });
        s.waehle_platz(1);
        s.setze_automation(Automation {
            an: false,
            ..Automation::default()
        });
        s.waehle_platz(0);
        assert!(s.automation[0].an, "Platz 0 behaelt seine Rampe");
        assert!(!s.automation[1].an, "Platz 1 hat keine");
    }

    #[test]
    fn werte_ausserhalb_werden_geklemmt() {
        let mut s = Sequenzer::neu(48_000.0);
        s.setze_automation(Automation {
            an: true,
            ziel: AutoZiel::Lautstaerke,
            von: -5.0,
            bis: 9.0,
            start: 200,
            laenge: 200,
        });
        let a = s.automation[0];
        assert_eq!(a.von, 0.0);
        assert_eq!(a.bis, 1.0);
        assert_eq!(a.start, SCHRITTE as u8 - 1);
        assert_eq!(a.laenge, SCHRITTE as u8);
    }

    // -- Ein Fader je Stimme -----------------------------------

    /// Wie lang ein Sechzehntel bei 128 BPM und 48 kHz dauert: 5625 Samples.
    fn schrittlaenge() -> usize {
        (f64::from(FS) * 60.0 / (128.0 * 4.0)) as usize
    }

    /// Laesst die Faderrampe einlaufen, bevor gemessen wird.
    ///
    /// Bei tau = 12 ms braucht der Glaetter rund 5300 Samples, bis er auf seinen
    /// Zielwert einrastet - ein Sechzehntel bei 128 BPM sind 5625. Ohne diesen Vorlauf
    /// maesse ein Test die Rampe statt den Fader.
    fn rampe_einlaufen(s: &mut Sequenzer) {
        let _ = rendere(s, 12_000);
    }

    fn spitze(v: &[f32]) -> f32 {
        v.iter().fold(0.0f32, |m, x| m.max(x.abs()))
    }

    /// Wer eine Stimme zuzieht, zieht nur diese zu.
    ///
    /// Verglichen wird gegen ein Muster ohne Kick, nicht gegen eines mit voller
    /// Kick. Gegen ein Muster ohne Kick gilt die harte Aussage: Sample fuer Sample
    /// gleich, ohne jede Schwelle.
    #[test]
    fn stimme_leise_verschwindet_die_anderen_bleiben() {
        let bauen = |mit_kick: bool| {
            let mut s = Sequenzer::neu(FS);
            if mit_kick {
                s.setze_schritt(Stimme::Kick, 0, true);
            }
            s.setze_schritt(Stimme::Snare, 8, true);
            s
        };
        let mut mit = bauen(true);
        let mut ohne = bauen(false);
        let mut leise = bauen(true);
        leise.setze_stimme_gain(Stimme::Kick, 0.0);

        for s in [&mut mit, &mut ohne, &mut leise] {
            rampe_einlaufen(s);
            s.starte();
        }

        let schritt = schrittlaenge();
        let halb = schritt * 8;
        let a = rendere(&mut mit, schritt * SCHRITTE);
        let b = rendere(&mut ohne, schritt * SCHRITTE);
        let c = rendere(&mut leise, schritt * SCHRITTE);

        // Die Kontrolle zuerst: Ohne Absenkung ist in der ersten
        // Takthaelfte wirklich etwas zu hoeren. Ohne sie waere die Null
        // darunter wertlos - ein Melder, der immer null misst, meldet auch
        // dann Erfolg, wenn gar nichts klingt.
        assert!(
            spitze(&a[..halb]) > 0.05,
            "die Kick der Referenz muss hoerbar sein, war {}",
            spitze(&a[..halb])
        );
        assert!(
            spitze(&c[..halb]) < 1e-6,
            "die zugezogene Kick muss schweigen, war {}",
            spitze(&c[..halb])
        );
        // Und die andere Haelfte gleich mit: Wer die Kick zuzieht, bekommt
        // genau das Muster ohne Kick - kein Sample daneben.
        assert_eq!(
            b, c,
            "eine zugezogene Kick muss klingen wie gar keine, die Snare unberuehrt"
        );
        assert!(
            spitze(&c[halb..]) > 0.05,
            "und die Snare muss ueberhaupt klingen, war {}",
            spitze(&c[halb..])
        );
    }

    /// Ein Clip folgt dem Fader seiner Stimme.
    ///
    /// Der Clip ersetzt den gebauten Klang, also muss er auch dessen Pegel erben.
    /// Bekaeme er ihn nicht, spraenge die Lautstaerke in dem Moment, in dem jemand ein
    /// Sample auflegt - und der Fader waere nur die halbe Wahrheit ueber seine Stimme.
    #[test]
    fn clip_folgt_dem_pegel_seiner_stimme() {
        use crate::decode::TrackPuffer;
        use std::sync::Arc;

        let bauen = || {
            let mut s = Sequenzer::neu(FS);
            s.setze_schritt(Stimme::Kick, 0, true);
            // Ein Clip mit konstantem Pegel: Was hier ankommt, kommt vom
            // Clip - der gebaute Kick-Klang schweigt, sobald einer aufliegt.
            let pcm: Vec<f32> = vec![0.5; 20_000];
            let alt = s.setze_clip(
                Stimme::Kick,
                Some(Arc::new(TrackPuffer::fuer_test(
                    pcm.into_boxed_slice(),
                    1,
                    48_000,
                    20_000,
                ))),
            );
            assert!(alt.is_none(), "vorher lag nichts auf");
            s
        };

        let mut referenz = bauen();
        let mut leise = bauen();
        leise.setze_stimme_gain(Stimme::Kick, 0.0);

        rampe_einlaufen(&mut referenz);
        rampe_einlaufen(&mut leise);
        referenz.starte();
        leise.starte();

        let takt = schrittlaenge() * SCHRITTE;
        let a = rendere(&mut referenz, takt);
        let b = rendere(&mut leise, takt);

        assert!(
            spitze(&a) > 0.1,
            "die Kontrolle: der Clip muss ohne Absenkung hoerbar sein, war {}",
            spitze(&a)
        );
        assert!(
            spitze(&b) < 1e-6,
            "der Clip muss dem zugezogenen Fader folgen, war {}",
            spitze(&b)
        );
    }

    /// Ein laufender Fader ist etwas zu rechnen — auch bei Stille.
    ///
    /// `Mixer::alles_ruht` nimmt diese Antwort woertlich und steigt in `rendere` mit
    /// `aus.fill(0.0)` aus, bevor `naechstes()` gerufen wird - sonst froere die Rampe
    /// genau in dem Zustand ein, in dem die Engine nach dem Start steht (Sequenzer aus,
    /// kein Track, kein Testton), und der erste Schlag nach dem Start klaenge noch mit
    /// dem alten Faktor.
    #[test]
    fn ein_laufender_fader_zaehlt_zur_ruhe_dazu() {
        let mut s = Sequenzer::neu(FS);
        assert!(s.ruht(), "die Kontrolle: frisch gebaut ruht alles");

        s.setze_stimme_gain(Stimme::Kick, 0.0);
        assert!(
            !s.ruht(),
            "eine unterwegs befindliche Rampe ist Arbeit, auch ohne Klang"
        );

        // Und sie kommt an: nach dem Einlaufen darf der Mixer wieder
        // abkuerzen. Gemessen rastet der Glaetter bei tau = 12 ms nach rund
        // 5300 Samples ein; 12000 sind reichlich Rand.
        rampe_einlaufen(&mut s);
        assert!(
            s.ruht(),
            "eine angekommene Rampe darf den Mixer nicht ewig rechnen lassen"
        );
    }

    /// Der Fader wirkt auch dazwischen, nicht nur an den Anschlaegen.
    ///
    /// Die beiden Tests darueber pruefen nur still (-60 dB) gegen offen. Damit waere
    /// auch ein Schalter durchgekommen.
    #[test]
    fn der_fader_wirkt_auch_zwischen_den_anschlaegen() {
        let bauen = || {
            let mut s = Sequenzer::neu(FS);
            s.setze_schritt(Stimme::Kick, 0, true);
            s
        };
        let mut voll = bauen();
        let mut halb = bauen();
        halb.setze_stimme_gain(Stimme::Kick, stimme_faktor(-6.0));

        for s in [&mut voll, &mut halb] {
            rampe_einlaufen(s);
            s.starte();
        }

        let viertel = schrittlaenge() * 4;
        let a = spitze(&rendere(&mut voll, viertel));
        let b = spitze(&rendere(&mut halb, viertel));

        // Kontrolle: ohne Klang sagt ein Verhaeltnis nichts.
        assert!(a > 0.05, "die Kick der Referenz muss hoerbar sein, war {a}");

        // Beide Spitzen fallen auf dasselbe Sample - der Fader ist nach dem
        // Einlaufen eine reine Multiplikation. Das Verhaeltnis ist damit bis
        // auf f32-Rundung exakt, 1e-4 ist keine Not, sondern Rand.
        let verhaeltnis = b / a;
        assert!(
            (verhaeltnis - 0.501_187).abs() < 1e-4,
            "-6 dB muessen die halbe Amplitude ergeben, waren {verhaeltnis} (voll {a}, halb {b})"
        );
    }

    /// Ein Fader, der IM Lauf gezogen wird, rutscht - er springt nicht.
    ///
    /// Gemessen wird die Rampe selbst, an einem Clip mit konstantem Inhalt.
    #[test]
    fn der_fader_rutscht_er_springt_nicht() {
        use crate::decode::TrackPuffer;
        use std::sync::Arc;

        let mut s = Sequenzer::neu(FS);
        s.setze_schritt(Stimme::Kick, 0, true);
        let pcm: Vec<f32> = vec![0.5; 20_000];
        // Der Vorgaenger ist `None`, hier faellt also nichts. Trotzdem ausdruecklich
        // verworfen.
        assert!(
            s.setze_clip(
                Stimme::Kick,
                Some(Arc::new(TrackPuffer::fuer_test(
                    pcm.into_boxed_slice(),
                    1,
                    48_000,
                    20_000,
                ))),
            )
            .is_none(),
            "auf einer leeren Stimme wird nichts verdraengt"
        );
        rampe_einlaufen(&mut s);
        s.starte();

        let vorher = rendere(&mut s, 2_000);
        s.setze_stimme_gain(Stimme::Kick, 0.0);
        let waehrend = rendere(&mut s, 8_000);

        let hoehe = spitze(&vorher);
        assert!(
            hoehe > 0.1,
            "die Kontrolle: der Clip muss vorher stehen, war {hoehe}"
        );

        let groesster_schritt = waehrend
            .windows(2)
            .fold(0.0f32, |m, p| m.max((p[1] - p[0]).abs()));
        // Gerechnet: k = 1 - e^(-1/(0,012*48000)) = 0,0017345, mal der
        // Ausgangshoehe 0,315 sind 0,00055 im ersten und groessten Schritt.
        // 0,002 laesst reichlich Rand und faengt einen Sprung trotzdem: Der
        // waere 0,315 auf einmal, das 570-fache.
        assert!(
            groesster_schritt < 0.002,
            "kein Sample darf springen, groesster Schritt war {groesster_schritt}"
        );
        // Und die Rampe muss wirklich Rampe sein, nicht bloss langsam
        // ankommen: Nach 100 Samples (2 ms) steht sie rechnerisch noch bei
        // e^(-100/576) = 0,841 der Hoehe. Ein Sprung stuende hier auf null.
        assert!(
            waehrend[100] > hoehe * 0.75,
            "nach 2 ms darf der Fader erst ein Stueck gefallen sein, war {}",
            waehrend[100]
        );
        assert!(
            spitze(&waehrend[6_000..]) < 1e-6,
            "und nach 125 ms muss er unten angekommen sein, war {}",
            spitze(&waehrend[6_000..])
        );
    }

    // -- Swing und Humanize ------------------------------------
    //
    // Gemessen wird an den AUSLOESE-Frames, nicht am Signal: Ein Kick klingt 550 ms
    // nach, und bei dichten Mustern ueberlappen sich die Huellkurven.

    /// Bei welchem Sample der Sequenzer welchen Schritt ausgeloest hat.
    ///
    /// Direkter als `schrittwechsel`: Der misst den RASTERplatz, dieser den
    /// Anschlag. Swing und Humanize verschieben genau den Unterschied.
    fn ausloeser(s: &mut Sequenzer, n: usize) -> Vec<(u64, u64)> {
        let mut liste = Vec::new();
        let mut vorher = s.letzter_schritt;
        for _ in 0..n {
            let bei = s.sample;
            let _ = s.naechstes();
            if s.letzter_schritt != vorher {
                if let Some(index) = s.letzter_schritt {
                    liste.push((index, bei));
                }
                vorher = s.letzter_schritt;
            }
        }
        liste
    }

    /// Ein Sequenzer mit HiHat auf allen sechzehn Schritten, 128 BPM.
    fn hihat_auf_allem() -> Sequenzer {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_bpm(128.0);
        for schritt in 0..SCHRITTE {
            seq.setze_schritt(Stimme::HiHat, schritt, true);
        }
        seq
    }

    /// Wie lang ein Sechzehntel bei 128 BPM und 48 kHz ist: 5625 Samples.
    ///
    /// 5167,96875 gilt dagegen fuer 44,1 kHz.
    /// Hier laeuft alles auf 48 kHz, und 60/128/4 s sind dort glatt 5625.
    fn schrittlaenge_128() -> f64 {
        60.0 * f64::from(FS) / (128.0 * 4.0)
    }

    /// Swing schiebt nur die ungeraden Sechzehntel, und zwar um L*(2s-1).
    ///
    /// Bei s = 0,66 ist der Faktor 0,32; bei 128 BPM und 48 kHz sind das 5625 * 0,32 =
    /// 1800 Samples.
    #[test]
    fn swing_verschiebt_nur_die_off_beats() {
        let mut seq = hihat_auf_allem();
        seq.setze_swing(2.0 * 0.66 - 1.0);
        seq.starte();
        let treffer = ausloeser(&mut seq, 40_000);

        let l = schrittlaenge_128();
        let erwartet = l * 0.32;
        assert!(treffer.len() >= 5, "zu wenige Ausloeser: {}", treffer.len());
        for (index, bei) in treffer.iter().take(5) {
            let raster = *index as f64 * l;
            let versatz = *bei as f64 - raster;
            let soll = if index % 2 == 1 { erwartet } else { 0.0 };
            assert!(
                (versatz - soll).abs() < 2.0,
                "Schritt {index} fiel bei {bei} (Raster {raster:.1}), Versatz {versatz:.1} statt {soll:.1}"
            );
        }
    }

    /// Die Referenz wird VORHER gemessen. Und danach die Kontrolle: Bei 66 % muss der
    /// Vergleich ausschlagen, sonst besteht er auch, wenn `setze_swing` gar nichts tut.
    #[test]
    fn swing_0_5_ist_bitgleich_zum_alten() {
        let mut ohne = hihat_auf_allem();
        ohne.starte();
        let referenz = ausloeser(&mut ohne, 40_000);

        let mut mit = hihat_auf_allem();
        mit.setze_swing(2.0 * 0.5 - 1.0);
        mit.starte();
        assert_eq!(
            referenz,
            ausloeser(&mut mit, 40_000),
            "s = 0,5 darf keinen einzigen Frame verschieben"
        );

        let mut anders = hihat_auf_allem();
        anders.setze_swing(2.0 * 0.66 - 1.0);
        anders.starte();
        assert_ne!(
            referenz,
            ausloeser(&mut anders, 40_000),
            "bei 66 % muss sich etwas aendern - sonst misst der Vergleich nichts"
        );
    }

    /// Und das ganze Signal ist bei 50 Prozent Sample fuer Sample dasselbe.
    #[test]
    fn swing_0_5_klingt_wie_vorher() {
        let mut ohne = hihat_auf_allem();
        ohne.starte();
        let a = rendere(&mut ohne, 30_000);

        let mut mit = hihat_auf_allem();
        mit.setze_swing(0.0);
        mit.starte();
        assert_eq!(
            a,
            rendere(&mut mit, 30_000),
            "s = 0,5 darf kein Sample aendern"
        );
    }

    /// Humanize schleppt, es eilt nie.
    ///
    /// Ueber 1000 Ausloeser: kein Versatz vor dem Raster, keiner ueber der
    /// eingestellten Streuung, und eine echte Spanne dazwischen - sonst
    /// waere die Ziehung ein fester Betrag.
    #[test]
    fn humanize_schleppt_nie_vor() {
        let mut seq = hihat_auf_allem();
        // 20 ms bei 48 kHz sind 960 Frames.
        seq.setze_humanize(20.0, 0.0);
        seq.starte();
        let l = schrittlaenge_128();
        // Ein Sechzehntel ist bei 128 BPM und 48 kHz 5625 Frames lang;
        // 1000 davon sind 5,63 Mio. Sechs Millionen lassen Luft.
        let treffer = ausloeser(&mut seq, 6_000_000);
        assert!(treffer.len() >= 1000, "nur {} Ausloeser", treffer.len());

        let mut kleinster = f64::MAX;
        let mut groesster = f64::MIN;
        for (index, bei) in treffer.iter().take(1000) {
            let versatz = *bei as f64 - *index as f64 * l;
            // Der Rasterplatz liegt zwischen zwei Frames; ein Frame Rundung
            // nach unten ist kein Vorziehen.
            assert!(
                versatz > -1.5,
                "Schritt {index} kam VOR dem Raster: {versatz:.2}"
            );
            assert!(
                versatz <= 962.0,
                "Schritt {index} schleppte {versatz:.2} > 960 Frames"
            );
            kleinster = kleinster.min(versatz);
            groesster = groesster.max(versatz);
        }
        assert!(
            groesster - kleinster > 100.0,
            "die Streuung war nur {:.1} Frames - da wird nicht gewuerfelt",
            groesster - kleinster
        );
    }

    /// Dieselbe Saat, dieselbe Zahlenreihe - eine andere Einstellung eine
    /// andere.
    #[test]
    fn humanize_ist_mit_saat_wiederholbar() {
        let bauen = |ms: f32| {
            let mut seq = hihat_auf_allem();
            seq.setze_humanize(ms, 0.0);
            seq.starte();
            seq
        };
        let mut a = bauen(20.0);
        let mut b = bauen(20.0);
        let erste = ausloeser(&mut a, 200_000);
        assert_eq!(
            erste,
            ausloeser(&mut b, 200_000),
            "zwei Laeufe mit derselben Saat muessen gleich sein"
        );

        let mut c = bauen(5.0);
        assert_ne!(
            erste,
            ausloeser(&mut c, 200_000),
            "eine andere Streuung muss eine andere Reihe ergeben"
        );
    }

    /// Humanize streut auch die Anschlagstaerke - hoerbar am Signal.
    #[test]
    fn humanize_streut_die_anschlagstaerke() {
        let spitzen = |velocity: f32| {
            let mut seq = Sequenzer::neu(FS);
            seq.setze_bpm(128.0);
            for schritt in 0..SCHRITTE {
                seq.setze_schritt(Stimme::Kick, schritt, true);
            }
            seq.setze_humanize(0.0, velocity);
            seq.starte();
            let werte = rendere(&mut seq, 40_000);
            // Die Spitze im ersten Fuenftel jedes Schritts - dort steht der
            // Anschlag, bevor die Huelle faellt.
            let l = schrittlaenge_128() as usize;
            (0..7)
                .map(|i| {
                    let von = i * l;
                    let bis = (von + l / 5).min(werte.len());
                    spitze(&werte[von..bis])
                })
                .collect::<Vec<f32>>()
        };

        let gerade = spitzen(0.0);
        let gestreut = spitzen(0.4);
        let max_gerade = gerade.iter().copied().fold(0.0f32, f32::max);
        let min_gerade = gerade.iter().copied().fold(f32::MAX, f32::min);
        // Nicht null: Der Oszillator der Kick wird beim Anschlag nicht zurueckgesetzt
        // (Kopfkommentar von stimmen.rs), also faellt die Spitze je nach Phasenlage um ein
        // paar Promille anders aus.
        assert!(
            (max_gerade - min_gerade) / max_gerade < 0.05,
            "ohne Humanize duerfen die Anschlaege kaum schwanken: {gerade:?}"
        );
        let max = gestreut.iter().copied().fold(0.0f32, f32::max);
        let min = gestreut.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            (max - min) / max > 0.2,
            "mit Humanize muessen sie deutlich schwanken: {gestreut:?}"
        );
    }

    /// Der Versatz bleibt innerhalb des Schritts - auch am schnellsten Tempo.
    ///
    /// Bei 220 BPM ist L = 3272 Frames; Swing 0,5*L plus 30 ms Humanize waeren 1636 +
    /// 1440 = 3076.
    #[test]
    fn kein_schritt_faellt_bei_vollem_versatz_aus() {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_bpm(220.0);
        for schritt in 0..SCHRITTE {
            seq.setze_schritt(Stimme::HiHat, schritt, true);
        }
        seq.setze_swing(2.0 * SWING_MAX - 1.0);
        seq.setze_humanize(HUMANIZE_MS_MAX, HUMANIZE_VELOCITY_MAX);
        seq.starte();
        let treffer = ausloeser(&mut seq, 200_000);
        // 200 000 Frames bei L = 3272 sind 61 volle Schritte.
        let indizes: Vec<u64> = treffer.iter().map(|(i, _)| *i).collect();
        assert!(indizes.len() >= 60, "nur {} Ausloeser", indizes.len());
        for (n, index) in indizes.iter().enumerate() {
            assert_eq!(*index, n as u64, "Schritt {n} ist ausgefallen");
        }
    }

    // -- Ratchets und Choke -----------------------
    //
    // Gemessen wird an einem CLIP, nicht am gebauten Klang: Ein Clip aus genau einem
    // lauten Frame macht den Ausloeser sample-genau ablesbar.

    /// Ein Clip, der genau einen Frame lang klingt.
    fn klick() -> crate::decode::GeteilterTrack {
        let mut pcm = vec![0.0f32; 64];
        pcm[0] = 1.0;
        std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            1,
            48_000,
            64,
        ))
    }

    /// Ein Clip, der `frames` lang denselben Wert haelt.
    fn dauerton(wert: f32, frames: usize) -> crate::decode::GeteilterTrack {
        std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![wert; frames].into_boxed_slice(),
            1,
            48_000,
            frames,
        ))
    }

    fn klicks(s: &mut Sequenzer, n: usize) -> Vec<usize> {
        let mut aus = Vec::new();
        for i in 0..n {
            if s.naechstes().abs() > 0.1 {
                aus.push(i);
            }
        }
        aus
    }

    /// Ein Sequenzer mit Klick-Clip auf der HiHat, 128 BPM, nichts gesetzt.
    fn hihat_klick() -> Sequenzer {
        let mut seq = Sequenzer::neu(FS);
        seq.setze_bpm(128.0);
        assert!(seq.setze_clip(Stimme::HiHat, Some(klick())).is_none());
        seq
    }

    /// Zwei Belege, weil einer allein nichts sagt: Der Vergleich zweier Laeufe zeigt,
    /// dass ein ausdruecklich gesetztes `1` nichts anderes tut als die Vorgabe. Und die
    /// Onset-Liste zeigt, dass die Vorgabe selbst das einfache Raster ist: genau ein
    /// Anschlag je Schritt, genau auf `index * L`.
    #[test]
    fn ratchet_1_ist_bitgleich_zum_alten() {
        let laenge = schrittlaenge_128();

        let mut ohne = hihat_klick();
        let mut mit = hihat_klick();
        for schritt in 0..SCHRITTE {
            ohne.setze_schritt(Stimme::HiHat, schritt, true);
            mit.setze_schritt(Stimme::HiHat, schritt, true);
            mit.setze_schritt_ratchet(Stimme::HiHat, schritt, 1);
        }
        assert_eq!(mit.schritt_ratchets(Stimme::HiHat), [1; SCHRITTE]);
        ohne.starte();
        mit.starte();
        let a = rendere(&mut ohne, 96_000);
        let b = rendere(&mut mit, 96_000);
        assert_eq!(a, b, "Ratchet 1 klingt nicht wie die Vorgabe");

        let mut zaehl = hihat_klick();
        for schritt in 0..SCHRITTE {
            zaehl.setze_schritt(Stimme::HiHat, schritt, true);
        }
        zaehl.starte();
        let treffer = klicks(&mut zaehl, 96_000);
        assert_eq!(
            treffer.len(),
            // 96 000 Frames bei L = 5625 sind 17,07 Schritte, also die
            // Anschlaege 0 bis 17.
            18,
            "erwartet 18 Anschlaege, waren {treffer:?}"
        );
        for (n, bei) in treffer.iter().enumerate() {
            let soll = (n as f64 * laenge) as usize;
            assert_eq!(*bei, soll, "Anschlag {n} liegt bei {bei} statt {soll}");
        }
    }

    /// Ratchet 3 loest dreimal aus - bei 0, L/3 und 2L/3.
    ///
    /// Bei 128 BPM und 48 kHz ist L = 5625 Frames, ein Drittel also 1875.
    #[test]
    fn ratchet_3_loest_dreimal_im_schritt_aus() {
        let laenge = schrittlaenge_128();
        let mut seq = hihat_klick();
        seq.setze_schritt(Stimme::HiHat, 0, true);
        seq.setze_schritt_ratchet(Stimme::HiHat, 0, 3);
        seq.starte();
        let treffer = klicks(&mut seq, laenge as usize);
        assert_eq!(
            treffer.len(),
            3,
            "erwartet drei Anschlaege, waren {treffer:?}"
        );
        for (k, bei) in treffer.iter().enumerate() {
            let soll = (k as f64 * laenge / 3.0) as i64;
            let ab = (*bei as i64 - soll).abs();
            assert!(ab <= 1, "Anschlag {k} liegt bei {bei} statt {soll} (+-1)");
        }

        // Kontrolle zum Melder: Derselbe Schritt mit Ratchet 1 ergibt
        // genau einen Anschlag. Ohne sie bestuende der Test auch dann, wenn
        // die Zahl gar nicht gelesen wuerde und immer drei kaemen.
        let mut einer = hihat_klick();
        einer.setze_schritt(Stimme::HiHat, 0, true);
        einer.starte();
        assert_eq!(klicks(&mut einer, laenge as usize).len(), 1);
    }

    /// Swing verschiebt den ganzen Ratchet-Block, nicht nur den ersten.
    ///
    /// Waere nur der erste verschoben, klaenge der Roll bei Swing eng statt
    /// gleichmaessig.
    #[test]
    fn ratchet_mit_swing_verschiebt_den_ganzen_block() {
        let laenge = schrittlaenge_128();
        let baue = |swing: f32| {
            let mut seq = hihat_klick();
            seq.setze_schritt(Stimme::HiHat, 1, true);
            seq.setze_schritt_ratchet(Stimme::HiHat, 1, 3);
            seq.setze_swing(swing);
            seq.starte();
            seq
        };

        let mut gerade = baue(0.0);
        let ohne = klicks(&mut gerade, 3 * laenge as usize);
        assert_eq!(ohne.len(), 3, "ohne Swing erwartet drei: {ohne:?}");

        let mut geschwungen = baue(0.32);
        let mit = klicks(&mut geschwungen, 3 * laenge as usize);
        assert_eq!(mit.len(), 3, "mit Swing erwartet drei: {mit:?}");

        let soll = (laenge * 0.32) as i64;
        for k in 0..3 {
            let d = mit[k] as i64 - ohne[k] as i64;
            assert!(
                (d - soll).abs() <= 2,
                "Anschlag {k} ist um {d} statt {soll} Frames verschoben"
            );
        }
    }

    /// Ein Ratchet-Block ueberlebt die Schrittgrenze, ueber die Swing ihn
    /// hinausschiebt.
    ///
    /// Bei vollem Swing liegt der Anschlag eines ungeraden Sechzehntels aber schon bei
    /// `0,5 · L`, und die vierte Ratsche faellt dann bei `0,5 · L + 0,75 · L = 1,25 ·
    /// L` - hinter dem naechsten Rasterplatz. Sie darf dabei nicht verstummen.
    #[test]
    fn ratchet_ueberlebt_die_schrittgrenze() {
        let laenge = schrittlaenge_128();
        let mut seq = hihat_klick();
        seq.setze_schritt(Stimme::HiHat, 1, true);
        seq.setze_schritt_ratchet(Stimme::HiHat, 1, 4);
        // Der oberste Swing: Faktor 2s − 1 bei s = 0,75.
        seq.setze_swing(2.0 * SWING_MAX - 1.0);
        seq.starte();
        let treffer = klicks(&mut seq, 4 * laenge as usize);
        assert_eq!(
            treffer.len(),
            4,
            "alle vier Anschlaege muessen kommen, waren {treffer:?}"
        );
        // Und sie liegen weiter gleichmaessig: Swing verschiebt den ganzen
        // Block, er zieht ihn nicht auseinander.
        let dt = laenge / 4.0;
        for k in 1..4 {
            let ab = treffer[k] as f64 - treffer[k - 1] as f64;
            assert!(
                (ab - dt).abs() <= 2.0,
                "Abstand {k} ist {ab} statt {dt} Frames"
            );
        }
        // Kontrolle: Der letzte Anschlag liegt wirklich hinter dem
        // naechsten Rasterplatz - sonst pruefte der Test gar nichts.
        assert!(
            (treffer[3] as f64) > 2.0 * laenge,
            "der vierte Anschlag {} liegt vor dem naechsten Schritt {} - der Test misst nichts",
            treffer[3],
            2.0 * laenge
        );
    }

    /// Schlaegt dieselbe Stimme im naechsten Schritt selbst an, ist ihr
    /// alter Roll vorbei - „last note wins", wie beim Retrigger.
    #[test]
    fn ein_neuer_anschlag_schneidet_den_alten_roll_ab() {
        let laenge = schrittlaenge_128();
        let mut seq = hihat_klick();
        seq.setze_schritt(Stimme::HiHat, 1, true);
        seq.setze_schritt_ratchet(Stimme::HiHat, 1, 4);
        seq.setze_schritt(Stimme::HiHat, 2, true);
        seq.setze_swing(2.0 * SWING_MAX - 1.0);
        seq.starte();
        let treffer = klicks(&mut seq, (2.5 * laenge) as usize);
        assert_eq!(
            treffer.len(),
            4,
            "erwartet drei Ratschen und einen neuen Anschlag, waren {treffer:?}"
        );
        let grenze = 2.0 * laenge;
        assert!(
            (treffer[3] as f64 - grenze).abs() <= 2.0,
            "der vierte Treffer {} muss der Anschlag von Schritt 2 bei {} sein",
            treffer[3],
            grenze
        );
    }

    /// Ein Choke beendet den laufenden Clip als Rampe, nicht als Schalter.
    ///
    /// Zwei Dauerton-Clips in Gruppe 1. Ab dem Snare-Anschlag muss die Kick binnen der
    /// Rampenzeit verstummen - und dabei darf kein Sprung zwischen zwei Samples
    /// groesser als 0,05 sein (der Klick, gegen den `clip.rs` gebaut ist).
    #[test]
    fn choke_beendet_den_laufenden_clip_mit_rampe() {
        let laenge = schrittlaenge_128();
        let mut seq = Sequenzer::neu(FS);
        seq.setze_bpm(128.0);
        // Die Snare traegt Stille: Sie loest den Choke aus, ohne selbst
        // etwas zum Signal beizutragen. Sonst maesse der Sprungtest ihren
        // eigenen Einsatz mit.
        assert!(
            seq.setze_clip(Stimme::Kick, Some(dauerton(0.5, 96_000)))
                .is_none()
        );
        assert!(
            seq.setze_clip(Stimme::Snare, Some(dauerton(0.0, 96_000)))
                .is_none()
        );
        seq.setze_schritt(Stimme::Kick, 0, true);
        seq.setze_schritt(Stimme::Snare, 2, true);
        seq.setze_choke(Stimme::Kick, 1);
        seq.setze_choke(Stimme::Snare, 1);
        assert_eq!(seq.choke_gruppen()[Stimme::Kick.index()], 1);
        seq.starte();

        let werte = rendere(&mut seq, 30_000);
        let schnitt = (2.0 * laenge) as usize;
        // 8 ms sind bei 48 kHz 384 Frames.
        let rampe = (CHOKE_MS * 0.001 * FS) as usize;

        assert!(
            werte[schnitt - 1].abs() > 0.2,
            "vor dem Choke muss die Kick voll klingen, war {}",
            werte[schnitt - 1]
        );
        for (i, w) in werte.iter().enumerate().skip(schnitt + rampe + 2) {
            assert_eq!(
                *w, 0.0,
                "nach der Rampe muss Stille sein, Frame {i} ist {w}"
            );
        }
        // Der Sprungtest laesst den Einsatz bei Frame 0 aus - er ist ein
        // Anschlag und kein Choke.
        let mut groesster = 0.0f32;
        for i in 1_000..werte.len() {
            groesster = groesster.max((werte[i] - werte[i - 1]).abs());
        }
        assert!(
            groesster < 0.05,
            "groesster Sprung {groesster} - die Rampe knackt"
        );
        assert!(groesster > 0.0, "es wurde gar nichts abgebaut");
    }

    /// Gruppe 0 aendert nichts - Frame fuer Frame.
    #[test]
    fn choke_0_aendert_nichts() {
        let laenge = schrittlaenge_128();
        let baue = |gruppe: u8| {
            let mut seq = Sequenzer::neu(FS);
            seq.setze_bpm(128.0);
            let _ = seq.setze_clip(Stimme::Kick, Some(dauerton(0.5, 96_000)));
            let _ = seq.setze_clip(Stimme::Snare, Some(dauerton(0.0, 96_000)));
            seq.setze_schritt(Stimme::Kick, 0, true);
            seq.setze_schritt(Stimme::Snare, 2, true);
            if gruppe > 0 {
                seq.setze_choke(Stimme::Kick, gruppe);
                seq.setze_choke(Stimme::Snare, gruppe);
            }
            seq.starte();
            seq
        };

        // Gruppe ausdruecklich auf 0 gesetzt gegen nie angefasst.
        let mut ausdruecklich = baue(0);
        ausdruecklich.setze_choke(Stimme::Kick, 0);
        ausdruecklich.setze_choke(Stimme::Snare, 0);
        let mut nie_gesetzt = baue(0);
        let a = rendere(&mut ausdruecklich, 30_000);
        let b = rendere(&mut nie_gesetzt, 30_000);
        assert_eq!(a, b, "Gruppe 0 klingt nicht wie gar keine Gruppe");

        // Und die Kick klingt nach dem Snare-Schlag unveraendert weiter.
        let spaet = (2.0 * laenge) as usize + 2_000;
        assert!(
            (a[spaet] - a[100]).abs() < 1e-6,
            "ohne Gruppe muss der Pegel stehen: {} gegen {}",
            a[spaet],
            a[100]
        );

        // Kontrolle: Mit Gruppe 1 ist er es nicht. Ohne diese Zeilen
        // bestuende der Test auch dann, wenn der Choke gar nichts taete.
        let mut mit = baue(1);
        let c = rendere(&mut mit, 30_000);
        assert!(
            c[spaet].abs() < 1e-6,
            "mit Gruppe 1 muss sie still sein, war {}",
            c[spaet]
        );
    }

    // -- Kanalzug je Stimme ------------------------------------

    /// Kick auf jedem Viertel, sonst nichts.
    fn nur_kick() -> Sequenzer {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        for schritt in (0..SCHRITTE).step_by(4) {
            seq.setze_schritt(Stimme::Kick, schritt, true);
        }
        seq.starte();
        seq
    }

    /// Ohne Send aendert das Effektpaar kein Bit.
    ///
    /// Verglichen wird ueber `to_bits`, weil `-0.0 == 0.0` wahr ist und genau dieser
    /// Fall der ist, den eine Addition mit null kaputt macht.
    #[test]
    fn ohne_send_ist_der_sequenzer_bitgleich() {
        fn lauf(mit_geraet: bool) -> Vec<f32> {
            let mut seq = nur_kick();
            if mit_geraet {
                // Das Geraet stellen, aber keinen Send oeffnen: Wer am
                // Effekt dreht, ohne etwas hineinzuschicken, darf nichts
                // hoeren.
                seq.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.2, 0.8, 0.3);
            }
            (0..24_000).map(|_| seq.naechstes()).collect()
        }

        let ohne = lauf(false);
        let mit = lauf(true);
        for (i, (a, b)) in ohne.iter().zip(mit.iter()).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Frame {i} weicht ab: {a} statt {b} - das Paar rechnet ohne Send mit"
            );
        }

        let mut seq = nur_kick();
        seq.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.2, 0.8, 0.3);
        assert!(
            seq.stimmenfx_umgangen(),
            "ein Geraet ohne Send muss uebersprungen bleiben"
        );

        // Kontrolle: Ein offener Send veraendert den Lauf - sonst pruefte
        // der Vergleich oben nur, dass ein toter Effektweg tot ist.
        let mut mit_send = nur_kick();
        mit_send.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.2, 0.8, 0.3);
        mit_send.setze_stimme_send(Stimme::Kick, 1.0);
        assert!(!mit_send.stimmenfx_umgangen(), "ein Send schaltet es ein");
        let anders: Vec<f32> = (0..24_000).map(|_| mit_send.naechstes()).collect();
        assert!(
            ohne.iter().zip(anders.iter()).any(|(a, b)| a != b),
            "mit offenem Send muss sich der Lauf aendern"
        );
    }

    /// Eine weggenommene Stimme haelt die Engine nicht wach.
    #[test]
    fn eine_weggenommene_stimme_haelt_das_effektpaar_nicht_wach() {
        let mut seq = nur_kick();
        seq.setze_stimmen_zahl(STARTSPUREN as u8);
        seq.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.2, 0.5, 0.3);
        // Die letzte Stimme - genau die, die beim Verkleinern wegfaellt.
        let letzte = Stimme::von_index(STARTSPUREN - 1);
        seq.setze_stimme_send(letzte, 0.5);
        for _ in 0..4_000 {
            let _ = seq.naechstes();
        }
        assert!(!seq.stimmenfx_umgangen(), "der Send hat es eingeschaltet");

        seq.setze_stimmen_zahl(1);
        seq.halte_an();
        // Lange genug fuer jede Fahne und jede Rampe. `saeubere` gehoert
        // dazu: Dort wird die Umgehung nachgezogen, einmal je Block.
        for block in 0..600 {
            for _ in 0..480 {
                let _ = seq.naechstes();
            }
            seq.saeubere();
            if block > 200 && seq.ruht() {
                break;
            }
        }
        assert!(
            seq.ruht(),
            "nach dem Wegnehmen muss der Sequenzer wieder ruhen"
        );
        assert!(
            seq.stimmenfx_umgangen(),
            "und das Effektpaar wieder uebersprungen sein"
        );

        // Ein Send auf einer Stimme, die bleibt, haelt ihn nur wach, solange die Fahne
        // klingt. Kontrolle: gleich nach dem Stopp noch nicht - sonst pruefte der Test
        // nur, dass `ruht` irgendwann wahr wird.
        let mut offen = nur_kick();
        offen.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.2, 0.5, 0.3);
        offen.setze_stimme_send(Stimme::Kick, 0.5);
        for _ in 0..4_000 {
            let _ = offen.naechstes();
        }
        offen.halte_an();
        offen.saeubere();
        assert!(!offen.ruht(), "gleich nach dem Stopp klingt die Fahne");
        let mut bloecke = 0;
        while !offen.ruht() {
            for _ in 0..480 {
                let _ = offen.naechstes();
            }
            offen.saeubere();
            bloecke += 1;
            assert!(bloecke < 2_000, "ein offener Send haelt die Engine wach");
        }
        assert!(
            !offen.stimmenfx_umgangen(),
            "eingeschaltet bleibt es: Der Send steht noch offen"
        );
    }

    /// Nur die gesendete Stimme landet im Effekt.
    ///
    /// Zwei Laeufe desselben Musters, ein Unterschied.
    #[test]
    fn nur_die_gesendete_stimme_haengt_im_hall() {
        fn fahne(send: f32) -> f32 {
            let mut seq = nur_kick();
            seq.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.2, 0.9, 0.2);
            seq.setze_stimme_send(Stimme::Kick, send);
            // Zwei Sekunden spielen, dann anhalten und die Fahne messen.
            for _ in 0..96_000 {
                let _ = seq.naechstes();
            }
            seq.halte_an();
            // Eine halbe Sekunde ueberspringen, bevor gemessen wird.
            for _ in 0..24_000 {
                let _ = seq.naechstes();
            }
            let mut spitze = 0.0f32;
            for _ in 0..24_000 {
                spitze = spitze.max(seq.naechstes().abs());
            }
            spitze
        }

        let mit = fahne(1.0);
        let ohne = fahne(0.0);
        assert!(
            mit > ohne * 4.0 && mit > 1e-4,
            "mit Send muss die Fahne deutlich lauter sein: {mit} gegen {ohne}"
        );
    }

    /// Ein langer Basston als Clip - die Quelle, deren Inhalt die Messung
    /// kennt statt ihn zu pruefen.
    ///
    /// Sechzig Hertz liegen eine knappe Oktave unter der Trennstelle bei
    /// 250 Hz; das Tiefband traegt hier praktisch alles.
    fn basston(frames: usize, hz: f32) -> crate::decode::GeteilterTrack {
        let daten: Vec<f32> = (0..frames)
            .map(|i| (i as f32 / 48_000.0 * hz * std::f32::consts::TAU).sin() * 0.8)
            .collect();
        std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            daten.into_boxed_slice(),
            1,
            48_000,
            frames,
        ))
    }

    /// Ein durchgehender Basston auf der Kick-Stimme.
    fn kick_dauerton() -> Sequenzer {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_schritt(Stimme::Kick, 0, true);
        assert!(
            seq.setze_clip(Stimme::Kick, Some(basston(192_000, 60.0)))
                .is_none()
        );
        seq.starte();
        seq
    }

    /// Effektivwert in Dezibel - fuer einen Beat aussagekraeftiger als die
    /// Spitze, weil der Anschlag breitbandig ist und die Spitze traegt.
    fn rms_db(werte: &[f32]) -> f32 {
        let e: f64 = werte.iter().map(|x| f64::from(*x) * f64::from(*x)).sum();
        (10.0 * (e / werte.len() as f64).max(1e-30).log10()) as f32
    }

    /// Der zweite Lauf schickt dagegen genau das, was `mischungsbefehle` nach einem
    /// Geraetewechsel schickt: fuer jedes Band und jeden Filter den geltenden Wert, und
    /// der ist der neutrale.
    ///
    /// Die Kontrolle steht unten: Ein einziger Schnitt muss den Lauf
    /// veraendern, sonst misst der Vergleich zweimal dasselbe.
    #[test]
    fn ein_neutraler_stimmenzug_aendert_nichts() {
        fn lauf(mit_befehl: bool, kill: bool) -> Vec<f32> {
            let mut seq = nur_kick();
            if mit_befehl {
                for stimme in Stimme::alle_bis(STARTSPUREN) {
                    for band in [Band::Tief, Band::Mitte, Band::Hoch] {
                        seq.setze_stimme_eq(stimme, band, 1.0);
                    }
                    seq.setze_stimme_filter(stimme, 0.0, super::super::dsp::Q_NEUTRAL);
                    seq.setze_stimme_filter_art(stimme, Filterart::Sweep);
                }
            }
            if kill {
                seq.setze_stimme_eq(Stimme::Kick, Band::Tief, 0.0);
            }
            (0..24_000).map(|_| seq.naechstes()).collect()
        }

        let ohne = lauf(false, false);
        let mit = lauf(true, false);
        for (i, (a, b)) in ohne.iter().zip(mit.iter()).enumerate() {
            assert_eq!(
                a.to_bits(),
                b.to_bits(),
                "Frame {i} weicht ab: {a} statt {b} - der neutrale Zug rechnet mit"
            );
        }
        // Und die Umgehung ist wirklich eine.
        let mut seq = nur_kick();
        for band in [Band::Tief, Band::Mitte, Band::Hoch] {
            seq.setze_stimme_eq(Stimme::Kick, band, 1.0);
        }
        assert!(
            seq.zug_umgangen(Stimme::Kick),
            "neutrale Befehle haben den Zug eingeschaltet"
        );

        // Kontrolle: Ein Schnitt veraendert den Lauf.
        let geschnitten = lauf(true, true);
        assert!(
            ohne.iter().zip(geschnitten.iter()).any(|(a, b)| a != b),
            "ein Tiefband-Kill klingt genauso wie keiner - der Vergleich misst nichts"
        );
    }

    /// Das Tiefband der Kick auf null nimmt ihr den Bass.
    ///
    /// Gemessen wird an einem Basston auf der Kick-Stimme, dessen Inhalt die Probe
    /// kennt: 60 Hz, eine knappe Oktave unter der Trennstelle. Der gebaute Kick-Klang
    /// steht daneben als zweite Zahl, und die faellt deutlich kleiner aus - sein
    /// Anschlag beginnt bei 180 Hz und liegt damit zur Haelfte im Mittenband, das der
    /// Kill gar nicht anfasst.
    #[test]
    fn tiefband_der_kick_auf_null_nimmt_den_bass() {
        // Ein voller Takt bei 128 BPM sind 90_000 Frames bei 48 kHz.
        const FRAMES: usize = 90_000;

        // Die ersten 100 ms sind Einschwingen: Der Isolator faehrt seine
        // neun Filter hoch, und die Bandrampe braucht ihre 12 ms.
        const AB: usize = 4_800;

        let messe = |mit_clip: bool, kill: bool| -> f32 {
            let mut seq = if mit_clip {
                kick_dauerton()
            } else {
                nur_kick()
            };
            if kill {
                seq.setze_stimme_eq(Stimme::Kick, Band::Tief, 0.0);
            }
            let werte: Vec<f32> = (0..FRAMES).map(|_| seq.naechstes()).collect();
            rms_db(&werte[AB..])
        };

        let ton_offen = messe(true, false);
        let ton_zu = messe(true, true);
        let gebaut_offen = messe(false, false);
        let gebaut_zu = messe(false, true);
        println!(
            "Tiefband-Kill auf der Kick: 60-Hz-Clip {:.2} dB (von {ton_offen:.2} auf \
             {ton_zu:.2}), gebauter Klang {:.2} dB (von {gebaut_offen:.2} auf {gebaut_zu:.2})",
            ton_zu - ton_offen,
            gebaut_zu - gebaut_offen,
        );
        assert!(
            ton_zu - ton_offen <= -30.0,
            "der Kill nimmt dem Basston nur {:.2} dB - das ist kein Kill",
            ton_zu - ton_offen
        );
        // Der gebaute Klang faellt weniger, aber er faellt: Ohne diese
        // Zusicherung koennte der Kill an ihm auch gar nichts tun.
        assert!(
            gebaut_zu - gebaut_offen <= -10.0,
            "der Kill nimmt dem gebauten Kick-Klang nur {:.2} dB",
            gebaut_zu - gebaut_offen
        );
    }

    /// Jede Stimme hat ihren eigenen Zug - der Nachbar bleibt unberuehrt.
    ///
    /// Die Kontrolle steht zuerst: Erst wird gezeigt, dass derselbe Griff
    /// an der eigenen Stimme sehr wohl wirkt.
    #[test]
    fn stimmenzuege_sind_getrennt() {
        const FRAMES: usize = 90_000;
        const AB: usize = 4_800;

        let mut offen = kick_dauerton();
        let a: Vec<f32> = (0..FRAMES).map(|_| offen.naechstes()).collect();
        let grund = rms_db(&a[AB..]);

        // Kontrolle: an der eigenen Stimme wirkt der Griff.
        let mut eigen = kick_dauerton();
        eigen.setze_stimme_eq(Stimme::Kick, Band::Tief, 0.0);
        let e: Vec<f32> = (0..FRAMES).map(|_| eigen.naechstes()).collect();
        assert!(
            rms_db(&e[AB..]) - grund < -30.0,
            "der Griff wirkt nicht einmal an der eigenen Stimme"
        );

        // Und jetzt derselbe Griff an drei anderen Stimmen.
        let mut fremd = kick_dauerton();
        for stimme in [Stimme::Snare, Stimme::HiHat, Stimme::Bass] {
            fremd.setze_stimme_eq(stimme, Band::Tief, 0.0);
            fremd.setze_stimme_filter(stimme, -0.9, super::super::dsp::Q_NEUTRAL);
        }
        let f: Vec<f32> = (0..FRAMES).map(|_| fremd.naechstes()).collect();
        let unterschied = rms_db(&f[AB..]) - grund;
        println!("fremde Zuege veraendern die Kick um {unterschied:.4} dB");
        assert!(
            unterschied.abs() < 0.5,
            "ein Griff an fremden Stimmen veraendert die Kick um {unterschied:.4} dB"
        );
    }

    /// Ein neutraler Zug kostet keinen Filterschritt.
    ///
    /// Gemessen wird dieselbe Maschine mit denselben acht klingenden
    /// Stimmen, einmal mit neutralen und einmal mit eingeschalteten Zuegen.
    /// Ein Vergleich von vier gegen acht Stimmen maesse etwas anderes - die
    /// Stimmen selbst kosten ja, und zwar unabhaengig vom Zug.
    #[test]
    fn ein_neutraler_zug_kostet_keinen_filterschritt() {
        use std::time::Instant;

        const FRAMES: usize = 48_000;

        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_stimmen_zahl(STARTSPUREN as u8);
        for i in 0..STARTSPUREN {
            let stimme = Stimme::von_index(i);
            assert!(seq.setze_clip(stimme, Some(tonclip(4_800))).is_none());
            for schritt in 0..SCHRITTE {
                seq.setze_schritt(stimme, schritt, true);
            }
        }
        seq.starte();

        let miss = |seq: &mut Sequenzer| {
            let _ = hoechster(seq, FRAMES / 10);
            let mut bestes = f64::INFINITY;
            for _ in 0..3 {
                let start = Instant::now();
                let hoch = hoechster(seq, FRAMES);
                let dauer = start.elapsed().as_secs_f64();
                assert!(hoch > 0.0, "kein Ton");
                bestes = bestes.min(dauer);
            }
            bestes
        };

        let neutral = miss(&mut seq);
        assert!(
            (0..STARTSPUREN).all(|i| seq.zug_umgangen(Stimme::von_index(i))),
            "die Zuege waren gar nicht neutral"
        );
        for i in 0..STARTSPUREN {
            seq.setze_stimme_eq(Stimme::von_index(i), Band::Tief, 0.5);
        }
        let aktiv = miss(&mut seq);

        println!(
            "Stimmenzug-Kosten fuer 1 s Ton bei 48 kHz, {STARTSPUREN} Stimmen:              neutral {:.2} ms | aktiv {:.2} ms | je Zug rund {:.3} ms",
            neutral * 1000.0,
            aktiv * 1000.0,
            (aktiv - neutral) / STARTSPUREN as f64 * 1000.0,
        );
        assert!(
            aktiv > neutral * 1.15,
            "acht aktive Zuege kosten nicht mehr als acht neutrale \
             ({neutral:.5} s vs {aktiv:.5} s) - wird die Umgehung wirklich genommen?"
        );
        assert!(
            aktiv < 0.2,
            "acht aktive Zuege brauchen {aktiv:.4} s fuer 1 s Ton - viel zu nah an der Frist"
        );
    }
}
