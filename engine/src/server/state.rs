//! Der geteilte Zustand des Steuer-Pfads.
//!
//! Hier — und nur hier — darf ein `Mutex` stehen. Der Audio-Callback sieht ihn nie.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Instant;

use super::protocol::{
    AudioStatus, Ausgangsspitzen, BoothStatus, CueStatus, DeckStatus, Event, Kanalpegel, Mischung,
    Pegel, PitchGrenze, SchnittKausalkette, SchnittSpurStaende, SchnittSpurStand, SchnittStatus,
    SequenzerStatus, StreamBericht,
};
use crate::audio::AudioHandle;
use crate::audio::{MAX_STIMMEN, SCHRITTE, Stimme};
use crate::commands::{AudioBefehl, SEQ_ADRESSEN, SeqBefehl, Seqadresse};
use crate::deck::{DeckId, MAX_KANAELE};

pub const ANZAHL_HOTCUES: usize = 8;

/// Wie viele Instrumentenspuren alle laufenden Sequenzer zusammen führen
/// dürfen: siebzehn Sequenzer zu je sechzehn Spuren.
///
/// Mehr Spuren gibt es je Sequenzer, aber nicht in allen zugleich: Schon 16
/// Deck-Sequenzer mit je 16 Pad-Spuren kosten einen großen Teil der Periode.
pub const SPUREN_GESAMT_MAX: usize = SEQ_ADRESSEN * 16;

/// Swing und Humanize, wie sie im Steuer-Pfad stehen.
///
/// Die Reglerstellung, nicht der Faktor. Der Callback bekommt `2s − 1` als
/// fertige Zahl; hier steht `s`, weil der Statusbericht und der Offline-Render
/// dieselbe Angabe brauchen, die die Oberfläche anzeigt.
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Groove {
    /// Die Swing-Stellung, 0,5 bis 0,75. 0,5 ist gerade.
    pub swing: f32,
    /// Streuung des Auslösers in Millisekunden, 0 bis 30.
    pub humanize_ms: f32,
    /// Streuung der Anschlagstärke als Anteil, 0 bis 0,5.
    pub humanize_velocity: f32,
}

/// Klangart und Reglerwerte aller Stimmen als eine unteilbare Wahrheit.
///
/// Ein Preset wechselt beides gemeinsam.
#[derive(Debug, Clone, Copy, PartialEq)]
struct SeqKlangstand {
    arten: [crate::audio::Klangart; MAX_STIMMEN],
    werte: [[f32; crate::audio::KLANG_PARAM_ZAHL]; MAX_STIMMEN],
    /// Unter demselben Schloss wie Art und Werte, und aus demselben Grund: Ein
    /// Preset ist genau die Verbindung aus beidem.
    ///
    /// `None` heisst „von Hand eingestellt".
    presets: [Option<&'static str>; MAX_STIMMEN],
}

impl Default for SeqKlangstand {
    fn default() -> Self {
        Self {
            arten: std::array::from_fn(crate::audio::Klangart::vorgabe),
            werte: [crate::audio::KlangParam::vorgaben(); MAX_STIMMEN],
            presets: [None; MAX_STIMMEN],
        }
    }
}

impl Default for Groove {
    fn default() -> Self {
        Self {
            swing: crate::audio::SWING_VORGABE,
            humanize_ms: 0.0,
            humanize_velocity: 0.0,
        }
    }
}

impl Groove {
    /// Der fertige Faktor `2s − 1` für den Callback.
    ///
    /// Steht hier und nicht an drei Stellen.
    pub fn swing_faktor(&self) -> f32 {
        (2.0 * self.swing - 1.0).clamp(0.0, 2.0 * crate::audio::SWING_MAX - 1.0)
    }
}

/// Beide Enden des Rückkanals für den Aufnahme-Lesegriff.
///
/// Der Schreib-Thread schickt den Griff nach dem Ende zurück; der nächste
/// Aufnahmestart holt ihn hier ab. So bleibt der Ringbuffer über die ganze Laufzeit
/// derselbe und im Callback stirbt nie einer.
type Rueckkanal = (
    std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
    std::sync::mpsc::Receiver<rtrb::Consumer<f32>>,
);

/// Je Deck die Marken seines Titels und die anderen Decks mit demselben Titel.
type TitelLage = [(Vec<crate::bibliothek::TitelMarke>, Vec<DeckId>); MAX_KANAELE];

/// Länge des Sitzungstokens in Bytes vor der Hex-Kodierung.
/// 16 Byte = 128 Bit = nicht erratbar.
const TOKEN_BYTES: usize = 16;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mithoerwunsch {
    pub anlage: bool,
    pub kopfhoerer: bool,
    /// Vorverstaerker in dB. Vorgabe wie Kanalfader und Kopfhoerer.
    pub db: f32,
    /// Ob der Ring schon beim Callback liegt.
    ///
    /// Er wandert genau einmal je Eingangsstrom hinueber - beim ersten
    /// Einschalten. Ausschalten holt ihn nicht zurueck: Ein ruhender Ring
    /// kostet nichts (der Eingang fuellt ihn nicht), und ihn hin und her
    /// zu reichen waere zweimal Gelegenheit, ihn zu verlieren.
    #[serde(skip)]
    pub ring_uebergeben: bool,
}

impl Default for Mithoerwunsch {
    fn default() -> Self {
        Self {
            anlage: false,
            kopfhoerer: false,
            db: crate::audio::MITHOEREN_START_DB,
            ring_uebergeben: false,
        }
    }
}

/// Der Neuaufbau nach einem Gerätewechsel liest `laeuft` aus der Telemetrie, dem angewendeten Stand. Ein Stop,
/// der noch im alten Ring liegt (Rückstau unter einem Sturm), ist dort nicht zu sehen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaufWunsch {
    Unbekannt,
    An,
    Aus,
}

impl LaufWunsch {
    fn aus_byte(b: u8) -> Self {
        match b {
            1 => Self::An,
            2 => Self::Aus,
            _ => Self::Unbekannt,
        }
    }

    fn zu_byte(self) -> u8 {
        match self {
            Self::Unbekannt => 0,
            Self::An => 1,
            Self::Aus => 2,
        }
    }
}

/// Ein angenommener, noch nicht im Callback angewendeter Auftrag gewinnt.
/// Nach seiner Bestätigung gilt der tatsächliche Zustand, auch bei Trackende
/// oder erschöpfter Quelle. Die Nummer gehört immer zum aktiven Handle;
/// ein Neuaufbau sendet sie erst nach der vollständigen Wiederherstellung.
pub fn laeuft_aus_transport(
    wunsch: LaufWunsch,
    angefordert: u64,
    angewendet: u64,
    telemetrie_laeuft: bool,
) -> bool {
    if angefordert > angewendet {
        match wunsch {
            LaufWunsch::An => return true,
            LaufWunsch::Aus => return false,
            LaufWunsch::Unbekannt => {}
        }
    }
    telemetrie_laeuft
}

/// Der wirksame Stimmenkanalzug je Sampler; global liegt er weiter in Mischung.
///
/// Auf der Leitung und in der Datei so breit wie der Sequenzer, nicht wie die
/// Decke. Im Speicher trägt jedes Feld [`MAX_STIMMEN`] Einträge; geschrieben
/// werden `max(ALT_SPURBREITE, breite, letzte abweichende Spur + 1)`.
#[derive(Debug, Clone, Copy)]
pub struct SeqKanalzug {
    seq_stimme_gain_db: [f32; MAX_STIMMEN],
    seq_stimme_eq: [[f32; 3]; MAX_STIMMEN],
    seq_stimme_isolator: [bool; MAX_STIMMEN],
    seq_stimme_filter: [f32; MAX_STIMMEN],
    seq_stimme_guete: [f32; MAX_STIMMEN],
    seq_stimme_filter_typ: [crate::server::protocol::Filterwahl; MAX_STIMMEN],
    seq_stimme_send: [f32; MAX_STIMMEN],
    seq_fx_typ: crate::server::protocol::EffektWahl,
    seq_fx_beats: f64,
    seq_fx_laenge: f32,
    seq_fx_daempfung: f32,
    /// Die Tonhöhe des Clips je Stimme, in Halbtönen.
    seq_clip_tonhoehe: [f32; MAX_STIMMEN],
    /// Keine Aussage über den Klang: Der Spiegel setzt hier seine
    /// Spurbreite ([`SeqSpiegel::seq_breite`]), damit der Bericht jede
    /// laufende Spur trägt — auch eine, deren Zug neutral steht. Gelesen aus
    /// einer Datei ist es die längste Liste darin. Nie unter
    /// [`crate::audio::ALT_SPURBREITE`].
    breite: u8,
}

impl Default for SeqKanalzug {
    fn default() -> Self {
        Self::aus_mischung(&Mischung::default())
    }
}

/// Die Leitungs- und Dateiform des [`SeqKanalzug`].
#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct SeqKanalzugDraht<'a> {
    seq_stimme_gain_db: &'a [f32],
    seq_stimme_eq: &'a [[f32; 3]],
    seq_stimme_isolator: &'a [bool],
    seq_stimme_filter: &'a [f32],
    seq_stimme_guete: &'a [f32],
    seq_stimme_filter_typ: &'a [crate::server::protocol::Filterwahl],
    seq_stimme_send: &'a [f32],
    seq_fx_typ: crate::server::protocol::EffektWahl,
    seq_fx_beats: f64,
    seq_fx_laenge: f32,
    seq_fx_daempfung: f32,
    seq_clip_tonhoehe: &'a [f32],
}

/// Was beim Lesen ankommt: dieselben Felder als Listen beliebiger Länge.
#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SeqKanalzugRoh {
    seq_stimme_gain_db: Vec<f32>,
    seq_stimme_eq: Vec<[f32; 3]>,
    seq_stimme_isolator: Vec<bool>,
    seq_stimme_filter: Vec<f32>,
    seq_stimme_guete: Vec<f32>,
    seq_stimme_filter_typ: Vec<crate::server::protocol::Filterwahl>,
    seq_stimme_send: Vec<f32>,
    seq_fx_typ: crate::server::protocol::EffektWahl,
    seq_fx_beats: f64,
    seq_fx_laenge: f32,
    seq_fx_daempfung: f32,
    #[serde(default)]
    seq_clip_tonhoehe: Vec<f32>,
}

/// Legt eine gelesene Liste über die Vorgaben und gibt ihre Länge zurück.
/// Mehr als [`MAX_STIMMEN`] Einträge sind ein Fehler mit Namen — nicht still
/// abgeschnitten.
fn spurliste_lesen<T: Copy, E: serde::de::Error>(
    feld: &str,
    quelle: &[T],
    ziel: &mut [T; MAX_STIMMEN],
) -> Result<usize, E> {
    if quelle.len() > MAX_STIMMEN {
        return Err(E::custom(format!(
            "{feld} trägt {} Spuren; höchstens {MAX_STIMMEN} sind erlaubt",
            quelle.len()
        )));
    }
    ziel[..quelle.len()].copy_from_slice(quelle);
    Ok(quelle.len())
}

/// Die ersten `breite` Einträge einer Liste je Spur.
///
/// Der Spiegel hält jedes Feld in voller Deckenbreite ([`MAX_STIMMEN`]); der
/// Bericht trägt nur die Spurbreite des Sequenzers.
pub(crate) fn spuren_bis<T: Clone>(feld: &[T], breite: usize) -> Vec<T> {
    feld[..breite.min(feld.len())].to_vec()
}

impl serde::Serialize for SeqKanalzug {
    fn serialize<S: serde::Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        let n = self.draht_breite();
        let draht = SeqKanalzugDraht {
            seq_stimme_gain_db: &self.seq_stimme_gain_db[..n],
            seq_stimme_eq: &self.seq_stimme_eq[..n],
            seq_stimme_isolator: &self.seq_stimme_isolator[..n],
            seq_stimme_filter: &self.seq_stimme_filter[..n],
            seq_stimme_guete: &self.seq_stimme_guete[..n],
            seq_stimme_filter_typ: &self.seq_stimme_filter_typ[..n],
            seq_stimme_send: &self.seq_stimme_send[..n],
            seq_fx_typ: self.seq_fx_typ,
            seq_fx_beats: self.seq_fx_beats,
            seq_fx_laenge: self.seq_fx_laenge,
            seq_fx_daempfung: self.seq_fx_daempfung,
            seq_clip_tonhoehe: &self.seq_clip_tonhoehe[..n],
        };
        serde::Serialize::serialize(&draht, s)
    }
}

impl<'de> serde::Deserialize<'de> for SeqKanalzug {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let roh = <SeqKanalzugRoh as serde::Deserialize>::deserialize(d)?;
        let mut k = Self::default();
        let laengen = [
            spurliste_lesen::<_, D::Error>(
                "seqStimmeGainDb",
                &roh.seq_stimme_gain_db,
                &mut k.seq_stimme_gain_db,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqStimmeEq",
                &roh.seq_stimme_eq,
                &mut k.seq_stimme_eq,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqStimmeIsolator",
                &roh.seq_stimme_isolator,
                &mut k.seq_stimme_isolator,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqStimmeFilter",
                &roh.seq_stimme_filter,
                &mut k.seq_stimme_filter,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqStimmeGuete",
                &roh.seq_stimme_guete,
                &mut k.seq_stimme_guete,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqStimmeFilterTyp",
                &roh.seq_stimme_filter_typ,
                &mut k.seq_stimme_filter_typ,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqStimmeSend",
                &roh.seq_stimme_send,
                &mut k.seq_stimme_send,
            )?,
            spurliste_lesen::<_, D::Error>(
                "seqClipTonhoehe",
                &roh.seq_clip_tonhoehe,
                &mut k.seq_clip_tonhoehe,
            )?,
        ];
        k.seq_fx_typ = roh.seq_fx_typ;
        k.seq_fx_beats = roh.seq_fx_beats;
        k.seq_fx_laenge = roh.seq_fx_laenge;
        k.seq_fx_daempfung = roh.seq_fx_daempfung;
        let gelesen = laengen.into_iter().max().unwrap_or(0);
        Ok(k.mit_breite(gelesen))
    }
}

impl SeqKanalzug {
    pub fn pruefe(self) -> Result<(), String> {
        let in_bereich = |werte: &[f32], min: f32, max: f32| {
            werte
                .iter()
                .all(|v| v.is_finite() && (min..=max).contains(v))
        };
        let korrekt = in_bereich(
            &self.seq_stimme_gain_db,
            crate::audio::STIMME_MIN_DB,
            crate::audio::STIMME_MAX_DB,
        ) && self
            .seq_stimme_eq
            .iter()
            .all(|band| in_bereich(band, 0.0, 1.0))
            && in_bereich(&self.seq_stimme_filter, -1.0, 1.0)
            && in_bereich(
                &self.seq_stimme_guete,
                crate::audio::dsp::Q_MIN,
                crate::audio::dsp::Q_MAX,
            )
            && in_bereich(&self.seq_stimme_send, 0.0, 1.0)
            && self.seq_fx_beats.is_finite()
            && (0.0..=8.0).contains(&self.seq_fx_beats)
            && in_bereich(&[self.seq_fx_laenge], 0.0, 20.0)
            && in_bereich(&[self.seq_fx_daempfung], 0.0, 1.0)
            && in_bereich(
                &self.seq_clip_tonhoehe,
                -crate::audio::CLIP_TONHOEHE_MAX,
                crate::audio::CLIP_TONHOEHE_MAX,
            );
        if korrekt {
            Ok(())
        } else {
            Err("Das Muster enthält einen ungültigen Stimmenkanalzug".into())
        }
    }
    pub fn befehle(self, adresse: Seqadresse, bpm: f64, stimmen: u8) -> Vec<AudioBefehl> {
        let mut aus = Vec::new();
        for s in crate::audio::Stimme::alle_bis(usize::from(stimmen).min(MAX_STIMMEN)) {
            let i = s.index();
            aus.push(
                SeqBefehl::StimmeGain(s, crate::audio::stimme_faktor(self.seq_stimme_gain_db[i]))
                    .an(adresse),
            );
            for (band, wert) in [
                crate::audio::dsp::Band::Tief,
                crate::audio::dsp::Band::Mitte,
                crate::audio::dsp::Band::Hoch,
            ]
            .into_iter()
            .zip(self.seq_stimme_eq[i])
            {
                let gain = crate::audio::dsp::knopf_zu_gain(
                    wert,
                    self.seq_stimme_isolator[i],
                    crate::audio::dsp::MAX_BOOST_DB,
                    crate::audio::dsp::MIN_EQ_DB,
                );
                aus.push(SeqBefehl::StimmeEq(s, band, gain).an(adresse));
            }
            aus.push(
                SeqBefehl::StimmeFilterTyp(s, self.seq_stimme_filter_typ[i].into()).an(adresse),
            );
            aus.push(
                SeqBefehl::StimmeFilter(s, self.seq_stimme_filter[i], self.seq_stimme_guete[i])
                    .an(adresse),
            );
            aus.push(SeqBefehl::StimmeSend(s, self.seq_stimme_send[i]).an(adresse));
            // Die Tonhöhe des Clips — sie gehört zum Kanalzug der Stimme und kommt darum mit
            // einem geladenen Muster zurück.
            aus.push(SeqBefehl::ClipTonhoehe(s, self.seq_clip_tonhoehe[i]).an(adresse));
        }
        aus.push(crate::server::protocol::seq_fx_befehl(
            adresse,
            self.seq_fx_typ,
            self.seq_fx_beats,
            self.seq_fx_laenge,
            self.seq_fx_daempfung,
            bpm,
        ));
        aus
    }
    pub fn aus_mischung(m: &Mischung) -> Self {
        Self {
            seq_stimme_gain_db: m.seq_stimme_gain_db,
            seq_stimme_eq: m.seq_stimme_eq,
            seq_stimme_isolator: m.seq_stimme_isolator,
            seq_stimme_filter: m.seq_stimme_filter,
            seq_stimme_guete: m.seq_stimme_guete,
            seq_stimme_filter_typ: m.seq_stimme_filter_typ,
            seq_stimme_send: m.seq_stimme_send,
            seq_fx_typ: m.seq_fx_typ,
            seq_fx_beats: m.seq_fx_beats,
            seq_fx_laenge: m.seq_fx_laenge,
            seq_fx_daempfung: m.seq_fx_daempfung,
            seq_clip_tonhoehe: m.seq_clip_tonhoehe,
            // Die Mischung kennt keine Breite; wer den Bericht baut, setzt sie mit
            // [`Self::mit_breite`] aus dem Spiegel.
            breite: crate::audio::ALT_SPURBREITE as u8,
        }
    }

    /// Dieselben Werte mit der Spurbreite des Sequenzers.
    ///
    /// Für Bericht, Abzug und Musterdatei: Sie müssen jede Spur tragen, die der
    /// Sequenzer führt, auch eine mit neutralem Zug. Geklemmt auf
    /// `ALT_SPURBREITE..=MAX_STIMMEN`.
    pub fn mit_breite(mut self, spuren: usize) -> Self {
        self.breite = spuren.clamp(crate::audio::ALT_SPURBREITE, MAX_STIMMEN) as u8;
        self
    }

    /// Ob der Zug einer Spur von der Vorgabe abweicht.
    fn spur_abweichend(&self, vorgabe: &Self, i: usize) -> bool {
        self.seq_stimme_gain_db[i] != vorgabe.seq_stimme_gain_db[i]
            || self.seq_stimme_eq[i] != vorgabe.seq_stimme_eq[i]
            || self.seq_stimme_isolator[i] != vorgabe.seq_stimme_isolator[i]
            || self.seq_stimme_filter[i] != vorgabe.seq_stimme_filter[i]
            || self.seq_stimme_guete[i] != vorgabe.seq_stimme_guete[i]
            || self.seq_stimme_filter_typ[i] != vorgabe.seq_stimme_filter_typ[i]
            || self.seq_stimme_send[i] != vorgabe.seq_stimme_send[i]
            || self.seq_clip_tonhoehe[i] != vorgabe.seq_clip_tonhoehe[i]
    }

    /// Wie viele Spuren dieser Kanalzug auf Leitung und Datei zeigt — für den Leser
    /// einer Musterdatei, der daraus die Spurbreite des Sequenzers nimmt.
    pub fn breite(&self) -> usize {
        self.draht_breite()
    }

    fn draht_breite(&self) -> usize {
        let vorgabe = Self::default();
        let inhalt = (0..MAX_STIMMEN)
            .rev()
            .find(|&i| self.spur_abweichend(&vorgabe, i))
            .map_or(0, |i| i + 1);
        usize::from(self.breite)
            .max(inhalt)
            .clamp(crate::audio::ALT_SPURBREITE, MAX_STIMMEN)
    }

    /// Das Effektpaar der Stimmen: Typ, Zeit in Beats, Länge, Höhen.
    pub fn effektpaar(&self) -> (crate::server::protocol::EffektWahl, f64, f32, f32) {
        (
            self.seq_fx_typ,
            self.seq_fx_beats,
            self.seq_fx_laenge,
            self.seq_fx_daempfung,
        )
    }

    pub fn mischung(self) -> Mischung {
        Mischung {
            seq_stimme_gain_db: self.seq_stimme_gain_db,
            seq_stimme_eq: self.seq_stimme_eq,
            seq_stimme_isolator: self.seq_stimme_isolator,
            seq_stimme_filter: self.seq_stimme_filter,
            seq_stimme_guete: self.seq_stimme_guete,
            seq_stimme_filter_typ: self.seq_stimme_filter_typ,
            seq_stimme_send: self.seq_stimme_send,
            seq_fx_typ: self.seq_fx_typ,
            seq_fx_beats: self.seq_fx_beats,
            seq_fx_laenge: self.seq_fx_laenge,
            seq_fx_daempfung: self.seq_fx_daempfung,
            seq_clip_tonhoehe: self.seq_clip_tonhoehe,
            ..Mischung::default()
        }
    }
}

/// Der Stimmenkanalzug eines Projekts aus `extensions.seqArbeitsplatz.kanalzug`, sonst die Vorgabe. Ein unlesbarer
/// oder ausserhalb liegender Kanalzug ist eine Absage mit Satz.
pub(crate) fn projekt_kanalzug(
    extensions: &crate::projekt::Parameters,
) -> Result<SeqKanalzug, String> {
    match extensions
        .get("seqArbeitsplatz")
        .and_then(|v| v.get("kanalzug"))
    {
        Some(v) => {
            let kanalzug: SeqKanalzug = serde_json::from_value(v.clone())
                .map_err(|e| format!("Sequenzer-Kanalzug ist ungültig: {e}"))?;
            kanalzug.pruefe()?;
            Ok(kanalzug)
        }
        None => Ok(SeqKanalzug::default()),
    }
}

/// Der Steuer-Pfad-Spiegel eines Sequenzers.
///
/// Mit dem Sequenzer je Deck gibt es sie je Adresse.
///
/// Ein Typ statt fuenfzehn Feldern mit Adressindex.
#[derive(Debug, Clone, Copy, Default, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqSpielstand {
    pub modus: super::protocol::Spielweise,
    pub uebergang_ms: f64,
    pub sustain: bool,
}
impl SeqSpielstand {
    pub fn aus_modus(modus: crate::audio::StimmenModus, rate: u32, sustain: bool) -> Self {
        use super::protocol::Spielweise;
        use crate::audio::StimmenModus;
        let (modus, frames) = match modus {
            StimmenModus::Poly => (Spielweise::Poly, 0),
            StimmenModus::Mono => (Spielweise::Mono, 0),
            StimmenModus::Legato { uebergang_frames } => (Spielweise::Legato, uebergang_frames),
            StimmenModus::Glide { gleit_frames } => (Spielweise::Glide, gleit_frames),
        };
        Self {
            modus,
            uebergang_ms: f64::from(frames) * 1000.0 / f64::from(rate.max(1)),
            sustain,
        }
    }
    pub fn zu_modus(self, rate: u32) -> crate::audio::StimmenModus {
        use super::protocol::Spielweise;
        use crate::audio::StimmenModus;
        let frames = (self.uebergang_ms * f64::from(rate) / 1000.0)
            .round()
            .clamp(0.0, f64::from(u32::MAX)) as u32;
        match self.modus {
            Spielweise::Poly => StimmenModus::Poly,
            Spielweise::Mono => StimmenModus::Mono,
            Spielweise::Legato => StimmenModus::Legato {
                uebergang_frames: frames,
            },
            Spielweise::Glide => StimmenModus::Glide {
                gleit_frames: frames,
            },
        }
    }
}

pub struct SeqSpiegel {
    seq_spielweisen: Mutex<[SeqSpielstand; MAX_STIMMEN]>,
    seq_kanalzug: Mutex<SeqKanalzug>,
    /// Das Sequenzer-Muster: je Stimme sechzehn Schritte.
    ///
    /// Liegt hier und nicht im Callback, obwohl der Callback es auch führt: Der
    /// Statusbericht braucht es, und ein Lock im Audio-Thread wäre verboten. Beide
    /// Seiten bekommen dieselben Befehle.
    seq_platz: Mutex<usize>,
    /// Das Muster aller acht Plaetze.
    seq_muster: Mutex<[[[bool; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS]>,
    /// Die Tonhöhe je Schritt, gespiegelt wie das Muster.
    ///
    /// Sie steht hier und nicht in der Telemetrie: Sechzehn Atomics für Werte, die sich
    /// nur bei Reglerbewegung ändern, wären dieselbe Verschwendung wie eine Geräteliste
    /// im Statusbericht. Der Callback führt dieselben Werte noch einmal — dasselbe
    /// Muster wie beim Sequenzer-Muster und aus demselben Grund.
    seq_noten: Mutex<[[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS]>,
    /// Die Kette, Glied für Glied: `(Platz, Wiederholungen)`.
    ///
    /// Wer die Kette sehen will, muss sie erfahren können.
    seq_kette: Mutex<[(u8, u8); crate::audio::KETTE_MAX]>,
    /// Die Notenlänge je Schritt, in Sechzehnteln — gespiegelt wie die Noten.
    seq_gates: Mutex<[[u8; SCHRITTE]; crate::audio::SLOTS]>,
    /// Die Anschlagstärke je Stimme und Schritt.
    seq_velocity: Mutex<[[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS]>,
    /// Wie oft ein Schritt auslöst, je Stimme und Schritt.
    ///
    /// Im Spiegel und nicht in der Telemetrie — dieselbe Begründung wie bei
    /// den Schrittnoten: 64 Zahlen, die sich nur bei einem Handgriff ändern,
    /// brauchen keine Atomics im Callback.
    seq_ratchet: Mutex<[[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS]>,
    /// Die Choke-Gruppe je Stimme. 0 heisst: keine.
    seq_choke: Mutex<[u8; MAX_STIMMEN]>,
    /// Klangart und Regler je Spur.
    ///
    /// Der Spiegel zum Callback: Status, Muster und Geraetewechsel lesen ihn, damit
    /// keiner von ihnen den Audio-Zustand anfassen muss. Die Wertetafel enthält weiter
    /// alle Klangarten: Ein Sub, der einmal auf Acid und zurück gestellt wird, findet
    /// so seine Tiefe wieder.
    seq_klangstand: Mutex<SeqKlangstand>,
    /// Der Dateiname des Audio-Clips je Stimme.
    ///
    /// Nur die Beschriftung. Ob ein Clip klingt, weiss allein der Callback und
    /// meldet es als Maske; hier steht, wie er heisst.
    seq_clip_namen: Mutex<[Option<String>; MAX_STIMMEN]>,
    /// Der Pfad desselben Clips.
    ///
    /// Neben dem Namen und nicht statt ihm: Der Name ist Beschriftung und
    /// geht über die Leitung, der Pfad ist Arbeitsmaterial und bleibt im
    /// Steuer-Pfad — die Oberfläche bekommt ihn nie. Gebraucht wird er beim
    /// Offline-Render eines Musters, das die Clip-Stimmen sonst still
    /// liesse: Ein Beat, dem die aufgelegten Samples fehlen, wäre eine
    /// stille Lüge über das, was man hört.
    seq_clip_pfade: Mutex<[Option<PathBuf>; MAX_STIMMEN]>,
    seq_clip_ausschnitte: Mutex<[Option<crate::audio::SampleAusschnitt>; MAX_STIMMEN]>,
    /// Die Brokerleihen halten die residenten Clip-Puffer im globalen
    /// Ressourcenhaushalt gepinnt. Der Callback bekommt daneben nur den
    /// Arc-Wert; Datei-I/O und Haushaltsbuchung bleiben im Steuerpfad.
    seq_clip_leihen: Mutex<
        [Option<crate::ressourcen::RessourcenLeihe<crate::decode::SamplerQuelle>>; MAX_STIMMEN],
    >,
    /// Und derselbe Clip als geteilter Puffer — für den Neuaufbau.
    ///
    /// Genau wie `deck_tracks` und aus genau demselben Grund. Mit dem Puffer hier ist
    /// die Wiederherstellung ein `Arc::clone` — kein zweites Dekodieren.
    seq_clip_tracks: Mutex<[Option<crate::decode::GeteilterTrack>; MAX_STIMMEN]>,
    /// Neuere Clip-Wahlen ueberholen laufende Decodes derselben Stimme.
    seq_clip_generation: [AtomicU64; MAX_STIMMEN],
    seq_muster_generation: AtomicU64,
    /// Die Rampe des bearbeiteten Musters, gespiegelt für den Bericht.
    seq_automation: Mutex<[crate::audio::Automation; crate::audio::SLOTS]>,
    /// Swing und Humanize, gespiegelt für den Bericht und den Offline-Render.
    ///
    /// Hier und nicht in der Telemetrie: Drei Zahlen, die sich nur bei
    /// Reglerbewegung ändern, brauchen keine Atomics im Callback — dieselbe
    /// Begründung, die schon bei den Schrittnoten steht. Und nicht in
    /// `Mischung`, weil die nur bei `hello` und bei Änderung über die Leitung
    /// geht: Der Groove gehört in den Sequenzer-Teil des Statusberichts, wo
    /// auch Tempo und Note stehen.
    seq_groove: Mutex<Groove>,

    /// Die Stimmenzahl, das Tempo und die Kettenlaenge — je Sequenzer.
    ///
    /// Sie stehen hier, obwohl die Telemetrie sie fuehrt: Ein Deck-Sequenzer hat keine
    /// Telemetrie.
    seq_stimmen: Mutex<u8>,
    seq_bpm: Mutex<f64>,
    seq_note: Mutex<u8>,
    seq_ketten_laenge: Mutex<u8>,
    /// Die Spurbreite dieses Sequenzers: wie viele Spuren Bericht, Abzug
    /// (`/seq-projekt`), Musterdatei und Kanalzug zeigen.
    ///
    /// Beginnt bei [`crate::audio::ALT_SPURBREITE`] = 16. Sie wächst und schrumpft nicht
    /// ([`Self::erweitere_seq_breite`]): Wer von 20 Spuren auf 12 zurückgeht, behält die
    /// Inhalte der Spuren 13 bis 20 im Bericht und in der Datei, genau wie eine
    /// weggenommene Spur unter sechzehn ihre Zeile behält.
    seq_breite: AtomicU8,
}

impl SeqSpiegel {
    pub fn seq_spielweisen(&self) -> [SeqSpielstand; MAX_STIMMEN] {
        *self
            .seq_spielweisen
            .lock()
            .unwrap_or_else(|v| v.into_inner())
    }
    pub fn setze_seq_spielstand(&self, stimme: Stimme, stand: SeqSpielstand) {
        self.seq_spielweisen
            .lock()
            .unwrap_or_else(|v| v.into_inner())[stimme.index()] = stand;
    }
    pub fn seq_kanalzug(&self) -> SeqKanalzug {
        *self.seq_kanalzug.lock().unwrap_or_else(|v| v.into_inner())
    }

    /// Ein frischer Spiegel — dieselben Vorgaben wie ein frischer
    /// `Sequenzer`.
    ///
    /// Kein `Default`-Ableiten: `36` als Vorgabenote, `1` als Gate und
    /// `VELOCITY_VORGABE` sind nicht die Null ihres Typs, und ein
    /// abgeleitetes `Default` traefe sie still nicht.
    pub fn neu() -> Self {
        Self {
            seq_kanalzug: Mutex::new(SeqKanalzug::default()),
            seq_spielweisen: Mutex::new([SeqSpielstand::default(); MAX_STIMMEN]),
            seq_platz: Mutex::new(0),
            seq_muster: Mutex::new([[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS]),
            // Dieselbe Vorgabe wie im Sequenzer: C2.
            seq_noten: Mutex::new([[[36; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS]),
            seq_kette: Mutex::new([(0, 1); crate::audio::KETTE_MAX]),
            seq_gates: Mutex::new([[1; SCHRITTE]; crate::audio::SLOTS]),
            seq_velocity: Mutex::new(
                [[[crate::audio::VELOCITY_VORGABE; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
            ),
            seq_ratchet: Mutex::new(
                [[[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
            ),
            seq_choke: Mutex::new([0; MAX_STIMMEN]),
            // Dieselben Vorgaben wie im Sequenzer selbst, aus denselben
            // Quellen gerechnet. Art und Werte beginnen gemeinsam.
            seq_klangstand: Mutex::new(SeqKlangstand::default()),
            seq_clip_namen: Mutex::new([const { None }; MAX_STIMMEN]),
            seq_clip_pfade: Mutex::new([const { None }; MAX_STIMMEN]),
            seq_clip_ausschnitte: Mutex::new([None; MAX_STIMMEN]),
            seq_clip_leihen: Mutex::new([const { None }; MAX_STIMMEN]),
            seq_clip_tracks: Mutex::new([const { None }; MAX_STIMMEN]),
            seq_clip_generation: [const { AtomicU64::new(0) }; MAX_STIMMEN],
            seq_muster_generation: AtomicU64::new(0),
            seq_automation: Mutex::new([crate::audio::Automation::default(); crate::audio::SLOTS]),
            seq_groove: Mutex::new(Groove::default()),
            // Dieselben Vorgaben wie ein frischer `Sequenzer`: acht Spuren
            // (`STARTSPUREN`), 128 BPM, keine Kette.
            seq_stimmen: Mutex::new(crate::audio::VORGABE_STIMMEN as u8),
            seq_bpm: Mutex::new(128.0),
            seq_note: Mutex::new(36),
            seq_ketten_laenge: Mutex::new(0),
            seq_breite: AtomicU8::new(crate::audio::ALT_SPURBREITE as u8),
        }
    }

    /// Wie viele Spuren Bericht, Abzug, Musterdatei und Kanalzug dieses Sequenzers
    /// zeigen.
    ///
    /// Mindestens [`crate::audio::ALT_SPURBREITE`], mindestens die laufenden Stimmen,
    /// höchstens [`MAX_STIMMEN`].
    pub fn seq_breite(&self) -> usize {
        usize::from(self.seq_breite.load(Ordering::Relaxed))
            .max(usize::from(self.seq_stimmen()))
            .clamp(crate::audio::ALT_SPURBREITE, MAX_STIMMEN)
    }

    /// Die Breite wächst auf `spuren`, falls sie kleiner ist — schrumpfen lässt sie
    /// sich hier nicht.
    pub fn erweitere_seq_breite(&self, spuren: usize) {
        let n = spuren.min(MAX_STIMMEN) as u8;
        self.seq_breite.fetch_max(n, Ordering::Relaxed);
    }

    /// Nie unter [`crate::audio::ALT_SPURBREITE`].
    pub fn setze_seq_breite(&self, spuren: usize) {
        let n = spuren.clamp(crate::audio::ALT_SPURBREITE, MAX_STIMMEN) as u8;
        self.seq_breite.store(n, Ordering::Relaxed);
    }

    /// Welcher Platz gerade bearbeitet wird.
    pub fn seq_platz(&self) -> usize {
        *self
            .seq_platz
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Merkt sich den bearbeiteten Platz. Gerufen an derselben Stelle, an
    /// der `SeqPlatz` in den Ring geht — nicht aus der Telemetrie.
    pub fn setze_seq_platz(&self, platz: usize) {
        let mut halter = self
            .seq_platz
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        *halter = platz.min(crate::audio::SLOTS - 1);
    }

    /// Schaltet einen Schritt im gemerkten Muster.
    pub fn setze_seq_schritt(&self, stimme: Stimme, schritt: usize, an: bool) -> bool {
        if schritt >= SCHRITTE {
            return false;
        }
        let p = self.seq_platz();
        let mut halter = self
            .seq_muster
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p][stimme.index()][schritt] = an;
        true
    }

    /// Das Muster aller Plaetze — nur fuer den Geraetewechsel.
    pub fn seq_muster_alle(&self) -> [[[bool; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS] {
        *self
            .seq_muster
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Die Tonhoehen aller Plaetze.
    pub fn seq_noten_alle_plaetze(&self) -> [[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS] {
        *self
            .seq_noten
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Die Notenlaengen aller Plaetze.
    pub fn seq_gates_alle(&self) -> [[u8; SCHRITTE]; crate::audio::SLOTS] {
        *self
            .seq_gates
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Die Anschlagstaerken aller Plaetze.
    pub fn seq_velocity_alle(&self) -> [[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS] {
        *self
            .seq_velocity
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Die Wiederholungszahlen aller Plaetze.
    pub fn seq_ratchets_alle(&self) -> [[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS] {
        *self
            .seq_ratchet
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Die Rampen aller Plaetze.
    pub fn seq_automation_alle(&self) -> [crate::audio::Automation; crate::audio::SLOTS] {
        *self
            .seq_automation
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Die Tonhöhen der Bass-Stimme im bearbeiteten Platz.
    pub fn seq_noten(&self) -> [u8; SCHRITTE] {
        self.seq_noten_alle()[crate::audio::Stimme::Bass.index()]
    }

    /// Die Tonhöhen aller Stimmen im bearbeiteten Platz.
    pub fn seq_noten_alle(&self) -> [[u8; SCHRITTE]; MAX_STIMMEN] {
        self.seq_noten_alle_plaetze()[self.seq_platz()]
    }

    /// Setzt die Tonhöhe eines Schritts einer Stimme im Spiegel.
    pub fn setze_seq_note(&self, stimme: Stimme, schritt: usize, note: u8) -> bool {
        if schritt >= SCHRITTE {
            return false;
        }
        let p = self.seq_platz();
        let mut halter = self
            .seq_noten
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p][stimme.index()][schritt] =
            note.clamp(crate::audio::MIN_NOTE, crate::audio::MAX_NOTE);
        true
    }

    /// Die Kette, wie sie im Steuer-Pfad steht.
    pub fn seq_kette(&self) -> Vec<[u8; 2]> {
        self.seq_kette
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .iter()
            .map(|(platz, wdh)| [*platz, *wdh])
            .collect()
    }

    /// Setzt ein Kettenglied im Spiegel — parallel zum Ringbuffer-Befehl.
    pub fn setze_seq_kettenglied(&self, index: usize, slot: u8, wiederholungen: u8) {
        if index >= crate::audio::KETTE_MAX {
            return;
        }
        let mut halter = self
            .seq_kette
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[index] = (slot, wiederholungen);
    }

    /// Die Notenlängen des bearbeiteten Platzes.
    pub fn seq_gates(&self) -> [u8; SCHRITTE] {
        self.seq_gates_alle()[self.seq_platz()]
    }

    pub fn setze_seq_gate(&self, schritt: usize, gate: u8) -> bool {
        if schritt >= SCHRITTE {
            return false;
        }
        let p = self.seq_platz();
        let mut halter = self
            .seq_gates
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p][schritt] = gate.clamp(1, SCHRITTE as u8);
        true
    }

    /// Die Anschlagstärken des bearbeiteten Platzes.
    pub fn seq_velocity(&self) -> [[u8; SCHRITTE]; MAX_STIMMEN] {
        self.seq_velocity_alle()[self.seq_platz()]
    }

    pub fn setze_seq_velocity(&self, stimme: Stimme, schritt: usize, wert: u8) -> bool {
        if schritt >= SCHRITTE {
            return false;
        }
        let p = self.seq_platz();
        let mut halter = self
            .seq_velocity
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p][stimme.index()][schritt] = wert.clamp(1, 127);
        true
    }

    /// Die Wiederholungszahlen des bearbeiteten Platzes.
    pub fn seq_ratchets(&self) -> [[u8; SCHRITTE]; MAX_STIMMEN] {
        self.seq_ratchets_alle()[self.seq_platz()]
    }

    pub fn setze_seq_ratchet(&self, stimme: Stimme, schritt: usize, anzahl: u8) -> bool {
        if schritt >= SCHRITTE {
            return false;
        }
        let p = self.seq_platz();
        let mut halter = self
            .seq_ratchet
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p][stimme.index()][schritt] = anzahl.clamp(1, crate::audio::RATCHET_MAX);
        true
    }

    /// Klangarten, Regler und Presetkennungen aller Spuren aus genau
    /// demselben Zeitpunkt.
    ///
    /// Drei Rückgaben und nicht drei Getter: Ein Preset ist genau die Verbindung
    /// aus Art, Reglern und Namen. Drei Einzelabfragen könnten während eines
    /// Presetwechsels drei Generationen erwischen — und dann stünde ein Name über einem
    /// fremden Klang.
    pub fn seq_klangstand(
        &self,
    ) -> (
        [crate::audio::Klangart; MAX_STIMMEN],
        [[f32; crate::audio::KLANG_PARAM_ZAHL]; MAX_STIMMEN],
        [Option<&'static str>; MAX_STIMMEN],
    ) {
        let stand = *self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        (stand.arten, stand.werte, stand.presets)
    }

    /// Ob hier noch niemand einen Klang gestellt hat: Art, Regler und Preset jeder Spur stehen auf der Werkvorgabe, und
    /// auf keiner liegt ein Clip. Dann nimmt ein Klangladen niemandem etwas weg.
    pub fn seq_klang_ist_vorgabe(&self) -> bool {
        let stand = *self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        stand == SeqKlangstand::default()
            && self
                .seq_clip_namen
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner())
                .iter()
                .all(Option::is_none)
    }

    /// Legt ein Preset auf eine Spur: Art, Regler und Kennung in einem Zug.
    ///
    /// Die Werte kommen fertig herein — derselbe Satz, den der Audiobefehl
    /// bekommen hat, damit Spiegel und Callback nicht auseinanderlaufen.
    pub fn setze_seq_preset(
        &self,
        stimme: Stimme,
        preset: &'static str,
        art: crate::audio::Klangart,
        werte: [f32; 3],
    ) {
        if art
            .regler()
            .iter()
            .zip(werte)
            .any(|(_, wert)| !wert.is_finite())
        {
            return;
        }
        let mut halter = self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.arten[stimme.index()] = art;
        for (param, wert) in art.regler().iter().copied().zip(werte) {
            halter.werte[stimme.index()][param.index()] = param.kanonisch(wert);
        }
        halter.presets[stimme.index()] = Some(preset);
    }

    /// Setzt die Kennung einer Spur ohne Art und Werte anzufassen.
    ///
    /// Der Weg, den das Laden eines gespeicherten Musters braucht: Dort
    /// stehen Art und Werte schon in der Datei, und die Kennung ist nur
    /// ihre Beschriftung. Ein unbekannter Name wird verworfen statt
    /// eingetragen — eine Datei aus einer neueren Fassung soll keinen
    /// Namen zeigen, den diese Engine nicht kennt.
    pub fn setze_seq_preset_kennung(&self, stimme: Stimme, preset: Option<&str>) {
        let kennung = preset.and_then(|id| crate::audio::presets::von_id(id).map(|p| p.id));
        let mut halter = self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.presets[stimme.index()] = kennung;
    }

    /// Stellt einen Regler einer Spur.
    pub fn setze_seq_klang_param(
        &self,
        stimme: Stimme,
        param: crate::audio::KlangParam,
        wert: f32,
    ) {
        if !wert.is_finite() {
            return;
        }
        // Verteidigung fuer Wiederherstellung und kuenftige Steuerpfade:
        // Was der Spiegel meldet, muss derselbe Wert sein, den der DSP
        // anwendet.
        let wert = param.kanonisch(wert);
        let mut halter = self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.werte[stimme.index()][param.index()] = wert;
        // Ein Handgriff am Regler ist kein Preset mehr. Die Kennung stehen zu lassen
        // hiesse, einen Namen zu zeigen, unter dem etwas anderes klingt.
        halter.presets[stimme.index()] = None;
    }

    /// Legt einen Klang auf eine Spur.
    pub fn setze_seq_klang(&self, stimme: Stimme, art: crate::audio::Klangart) {
        let mut halter = self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.arten[stimme.index()] = art;
        halter.presets[stimme.index()] = None;
    }

    /// Setzt Klangart und alle zu ihr sichtbaren Regler in einem Schritt.
    ///
    /// Die feste Dreierzeile ist der kleine Steuerpfad-Vertrag zum Echtzeitbefehl.
    /// Klangarten mit weniger Reglern ignorieren die übrigen Plätze.
    pub fn setze_seq_klangsatz(
        &self,
        stimme: Stimme,
        art: crate::audio::Klangart,
        werte: [f32; 3],
    ) {
        if art
            .regler()
            .iter()
            .zip(werte)
            .any(|(_, wert)| !wert.is_finite())
        {
            return;
        }

        let mut halter = self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.arten[stimme.index()] = art;
        for (param, wert) in art.regler().iter().copied().zip(werte) {
            halter.werte[stimme.index()][param.index()] = param.kanonisch(wert);
        }
        // Von Hand gesetzt, also ohne Kennung. Wer ein Preset meint, nimmt
        // `setze_seq_preset` — nur dort steht ein Name.
        halter.presets[stimme.index()] = None;
    }

    /// Ersetzt beim Musterladen Art und die vollständige Wertetafel einer Spur.
    ///
    /// Auch gespeicherte Werte passieren hier noch einmal die gemeinsame
    /// Kanonisierung. So bleibt die Methode sicher, falls künftig ein anderer
    /// Wiederherstellungspfad sie direkt aufruft.
    pub fn setze_seq_klangstand(
        &self,
        stimme: Stimme,
        art: crate::audio::Klangart,
        werte: [f32; crate::audio::KLANG_PARAM_ZAHL],
    ) {
        if werte.iter().any(|wert| !wert.is_finite()) {
            return;
        }
        let werte = std::array::from_fn(|i| {
            let param = crate::audio::KlangParam::ALLE[i];
            param.kanonisch(werte[i])
        });
        let mut halter = self
            .seq_klangstand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.arten[stimme.index()] = art;
        halter.werte[stimme.index()] = werte;
        // Die Kennung setzt der Aufrufer danach selbst
        // (`setze_seq_preset_kennung`): Beim Musterladen steht sie in der
        // Datei, sonst gibt es keine.
        halter.presets[stimme.index()] = None;
    }

    /// Die Choke-Gruppen aller Stimmen.
    pub fn seq_choke(&self) -> [u8; MAX_STIMMEN] {
        *self
            .seq_choke
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    pub fn setze_seq_choke(&self, stimme: Stimme, gruppe: u8) {
        let mut halter = self
            .seq_choke
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[stimme.index()] = gruppe.min(crate::audio::CHOKE_GRUPPEN);
    }

    /// Die Rampe des bearbeiteten Musters.
    pub fn seq_automation(&self) -> crate::audio::Automation {
        self.seq_automation_alle()[self.seq_platz()]
    }

    pub fn setze_seq_automation(&self, a: crate::audio::Automation) {
        let p = self.seq_platz();
        let mut halter = self
            .seq_automation
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p] = a;
    }

    /// Swing und Humanize, wie sie der Statusbericht meldet.
    pub fn seq_groove(&self) -> Groove {
        *self
            .seq_groove
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Setzt die Swing-Stellung. Der Faktor für den Callback entsteht
    /// daraus in [`Groove::swing_faktor`].
    pub fn setze_seq_swing(&self, anteil: f32) {
        let mut halter = self
            .seq_groove
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.swing = anteil;
    }

    /// Setzt Zeit- und Stärkestreuung in einem Zug — sie kommen als ein
    /// Befehl und gehören zusammen.
    pub fn setze_seq_humanize(&self, ms: f32, velocity: f32) {
        let mut halter = self
            .seq_groove
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.humanize_ms = ms;
        halter.humanize_velocity = velocity;
    }

    /// Löscht alle Schritte eines Platzes.
    ///
    /// Nur einen: „Schritte leeren" räumt auf, was man meint. Alle acht zu
    /// leeren wäre ein anderer Knopf und eine andere Frage.
    pub fn leere_seq_muster(&self, platz: usize) {
        if platz >= crate::audio::SLOTS {
            return;
        }
        let mut halter = self
            .seq_muster
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[platz] = [[false; SCHRITTE]; MAX_STIMMEN];
    }

    /// Kopiert einen Muster-Platz auf einen anderen.
    ///
    /// Sechs Spiegel, dieselben sechs wie im Sequenzer: Schritte, Tonhöhen,
    /// Notenlängen, Anschlagstärken, Ratschen und die Rampe.
    ///
    /// Sechs Schlösser nacheinander und kein gemeinsames: Jedes wird gehalten,
    /// gelesen, geschrieben und wieder losgelassen.
    pub fn kopiere_seq_platz(&self, von: usize, nach: usize) {
        if von >= crate::audio::SLOTS || nach >= crate::audio::SLOTS || von == nach {
            return;
        }
        macro_rules! kopiere {
            ($feld:ident) => {{
                let mut halter = self
                    .$feld
                    .lock()
                    .unwrap_or_else(|vergiftet| vergiftet.into_inner());
                halter[nach] = halter[von];
            }};
        }
        kopiere!(seq_muster);
        kopiere!(seq_noten);
        kopiere!(seq_gates);
        kopiere!(seq_velocity);
        kopiere!(seq_ratchet);
        kopiere!(seq_automation);
    }

    /// Ersetzt das Muster des bearbeiteten Platzes.
    pub fn setze_seq_muster(&self, neu: [[bool; SCHRITTE]; MAX_STIMMEN]) {
        let p = self.seq_platz();
        let mut halter = self
            .seq_muster
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p] = neu;
    }

    /// Die Clip-Namen als Liste, in der Reihenfolge der Stimmen.
    pub fn seq_clip_namen(&self) -> Vec<Option<String>> {
        match self.seq_clip_namen.lock() {
            Ok(n) => n.to_vec(),
            // Ein vergifteter Mutex heisst: Irgendwo ist ein Thread beim
            // Halten gepanickt. Die Beschriftung ist es nicht wert, deshalb
            // stehen zu bleiben - lieber keine Namen als kein Bericht.
            Err(_) => vec![None; MAX_STIMMEN],
        }
    }

    /// Trägt Name und Pfad eines Clips ein — oder nimmt beide heraus.
    ///
    /// Wird nach dem erfolgreichen Absenden gerufen.
    ///
    /// Ein Setter für alle drei Felder: Der Name ist die Beschriftung für die
    /// Oberfläche, der Pfad das Arbeitsmaterial für den Offline-Render, der Puffer das
    /// Material für den Neuaufbau.
    pub fn setze_seq_clip(
        &self,
        stimme: crate::audio::Stimme,
        eintrag: Option<(
            String,
            PathBuf,
            crate::decode::GeteilterTrack,
            crate::ressourcen::RessourcenLeihe<crate::decode::SamplerQuelle>,
        )>,
    ) {
        self.setze_seq_clip_mit_ausschnitt(stimme, eintrag, None);
    }

    /// Übernimmt den Clip samt Ursprung; nur nach erfolgreichem Audio-Senden.
    pub fn setze_seq_clip_mit_ausschnitt(
        &self,
        stimme: crate::audio::Stimme,
        eintrag: Option<(
            String,
            PathBuf,
            crate::decode::GeteilterTrack,
            crate::ressourcen::RessourcenLeihe<crate::decode::SamplerQuelle>,
        )>,
        ausschnitt: Option<crate::audio::SampleAusschnitt>,
    ) {
        let belegt = eintrag.is_some();
        let (name, pfad, puffer, leihe) = match eintrag {
            Some((n, p, t, l)) => (Some(n), Some(p), Some(t), Some(l)),
            None => (None, None, None, None),
        };
        if let Ok(mut n) = self.seq_clip_namen.lock() {
            n[stimme.index()] = name;
        }
        if let Ok(mut p) = self.seq_clip_pfade.lock() {
            p[stimme.index()] = pfad;
        }
        if let Ok(mut t) = self.seq_clip_tracks.lock() {
            t[stimme.index()] = puffer;
        }
        if let Ok(mut l) = self.seq_clip_leihen.lock() {
            l[stimme.index()] = leihe;
        }
        let mut a = self
            .seq_clip_ausschnitte
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        a[stimme.index()] = if belegt { ausschnitt } else { None };
    }

    /// Meldet eine Clip-Wahl vor ihrem asynchronen Start an.
    pub fn neue_seq_clip_generation(&self, stimme: crate::audio::Stimme) -> u64 {
        self.seq_clip_generation[stimme.index()].fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn neue_seq_muster_generation(&self) -> u64 {
        self.seq_muster_generation.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn seq_muster_generation(&self) -> u64 {
        self.seq_muster_generation.load(Ordering::SeqCst)
    }

    pub fn seq_clip_generation(&self, stimme: crate::audio::Stimme) -> u64 {
        self.seq_clip_generation[stimme.index()].load(Ordering::SeqCst)
    }

    /// Die Clip-Puffer aller Stimmen — nur für den Neuaufbau.
    ///
    /// `Arc::clone` je Stimme, kein Kopieren von Audiodaten. Über die
    /// Leitung geht davon nichts.
    pub fn seq_clip_tracks(&self) -> [Option<crate::decode::GeteilterTrack>; MAX_STIMMEN] {
        let halter = self
            .seq_clip_tracks
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.clone()
    }

    pub fn seq_clip_ausschnitte(&self) -> Vec<Option<crate::audio::SampleAusschnitt>> {
        self.seq_clip_ausschnitte
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .to_vec()
    }

    /// Die Clip-Pfade als Liste, in der Reihenfolge der Stimmen.
    ///
    /// Nur für den Offline-Render. Über die Leitung geht davon nichts.
    pub fn seq_clip_pfade(&self) -> Vec<Option<PathBuf>> {
        // `into_inner` statt eines leeren Ersatzes wie bei den Namen: Ein
        // fehlender Name ist eine fehlende Beschriftung, ein fehlender Pfad
        // eine stumme Stimme im gerenderten Beat. Der vergiftete Mutex hält
        // die Pfade weiterhin — sie hier wegzuwerfen wäre der grössere
        // Schaden.
        let halter = self
            .seq_clip_pfade
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter.to_vec()
    }

    /// Erfasst die Clip-Wahrheit eines Pads. Aufrufer halten die gemeinsame
    /// Audio-Spiegelfolge, damit die getrennten Mutex-Griffe einen Stand bilden.
    pub(crate) fn seq_clip_rueckweg_clip(
        &self,
        stimme: crate::audio::Stimme,
    ) -> SeqClipRueckwegClip {
        let i = stimme.index();
        let name = self
            .seq_clip_namen
            .lock()
            .unwrap_or_else(|v| v.into_inner())[i]
            .clone();
        let pfad = self
            .seq_clip_pfade
            .lock()
            .unwrap_or_else(|v| v.into_inner())[i]
            .clone();
        let track = self
            .seq_clip_tracks
            .lock()
            .unwrap_or_else(|v| v.into_inner())[i]
            .clone();
        let leihe = self
            .seq_clip_leihen
            .lock()
            .unwrap_or_else(|v| v.into_inner())[i]
            .clone();
        let ausschnitt = self
            .seq_clip_ausschnitte
            .lock()
            .unwrap_or_else(|v| v.into_inner())[i];
        SeqClipRueckwegClip {
            stimme,
            name,
            pfad,
            track,
            leihe,
            ausschnitt,
            nach_generation: 0,
        }
    }

    /// Das ganze Muster, für den Statusbericht.
    pub fn seq_muster(&self) -> [[bool; SCHRITTE]; MAX_STIMMEN] {
        self.seq_muster_alle()[self.seq_platz()]
    }

    /// Die Stimmenzahl dieses Sequenzers.
    pub fn seq_stimmen(&self) -> u8 {
        *self
            .seq_stimmen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Gerufen an derselben Stelle, an der `SeqStimmenZahl` in den Ring geht.
    ///
    /// Zieht die Spurbreite mit: Wer die siebzehnte Spur anlegt, erweitert den
    /// Sequenzer, und Bericht und Datei tragen sie von da an.
    pub fn setze_seq_stimmen(&self, anzahl: u8) {
        let anzahl = anzahl.clamp(1, crate::audio::MAX_STIMMEN as u8);
        let mut halter = self
            .seq_stimmen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        *halter = anzahl;
        drop(halter);
        self.erweitere_seq_breite(usize::from(anzahl));
    }

    /// Das zuletzt befohlene Tempo — nicht das angeglichene.
    pub fn seq_bpm(&self) -> f64 {
        *self
            .seq_bpm
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Gerufen an derselben Stelle, an der `SeqBpm` in den Ring geht.
    ///
    /// Unsinn kommt hier nicht an: `seqBpm` prueft den Bereich, bevor der
    /// Befehl gebaut wird. Die Wache steht trotzdem, weil ein NaN im Spiegel
    /// nach dem naechsten Geraetewechsel im Sequenzer laege.
    pub fn setze_seq_bpm(&self, bpm: f64) {
        if !bpm.is_finite() || bpm <= 0.0 {
            return;
        }
        let mut halter = self
            .seq_bpm
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        *halter = bpm;
    }

    pub fn seq_ketten_laenge(&self) -> u8 {
        *self
            .seq_ketten_laenge
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Gerufen an derselben Stelle, an der `SeqKettenLaenge` in den Ring geht.
    pub fn setze_seq_ketten_laenge(&self, laenge: u8) {
        let mut halter = self
            .seq_ketten_laenge
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        *halter = laenge.min(crate::audio::KETTE_MAX as u8);
    }

    /// Setzt alle Tonhöhen der Bass-Stimme — das tut der Notenregler.
    ///
    /// Wer die Tonspur einer anderen Stimme füllen will, setzt ihre Schritte einzeln.
    pub fn seq_note(&self) -> u8 {
        *self.seq_note.lock().unwrap_or_else(|v| v.into_inner())
    }

    pub fn setze_alle_seq_noten(&self, note: u8) {
        let geklemmt = note.clamp(crate::audio::MIN_NOTE, crate::audio::MAX_NOTE);
        *self.seq_note.lock().unwrap_or_else(|v| v.into_inner()) = geklemmt;
        let p = self.seq_platz();
        let mut halter = self
            .seq_noten
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[p][crate::audio::Stimme::Bass.index()] = [geklemmt; SCHRITTE];
    }
}

/// Bytes und Herkunft werden als ein unteilbarer Deck-Wellenstand publiziert.
#[derive(Clone)]
pub(super) struct Deckwelle {
    pub bytes: Arc<[u8]>,
    pub stand: u32,
    pub track_generation: u64,
    pub quellenfassung: String,
}

/// Steuerpfad-Snapshot eines Sample-Pads fuer den einmaligen Stapel-Rueckweg.
/// Die Samples bleiben geteilt; dieser Wert kopiert nur Arc- und Lease-Griffe.
#[derive(Clone)]
pub(crate) struct SeqClipRueckwegClip {
    pub(crate) stimme: crate::audio::Stimme,
    pub(crate) name: Option<String>,
    pub(crate) pfad: Option<PathBuf>,
    pub(crate) track: Option<crate::decode::GeteilterTrack>,
    pub(crate) leihe: Option<crate::ressourcen::RessourcenLeihe<crate::decode::SamplerQuelle>>,
    pub(crate) ausschnitt: Option<crate::audio::SampleAusschnitt>,
    pub(crate) nach_generation: u64,
}

/// Genau ein Rueckweg fuer den letzten atomaren Clip-Stapel der ganzen Engine.
#[derive(Clone)]
pub(crate) struct SeqClipRueckweg {
    pub(crate) adresse: Seqadresse,
    pub(crate) kennung: String,
    pub(crate) abtastrate: u32,
    pub(crate) clips: Vec<SeqClipRueckwegClip>,
}

/// Die siebzehn Sequenzer-Spiegel direkt auf dem Haufen: einer nach dem anderen gebaut und
/// verschoben, nie alle zugleich auf dem Stapel (siehe [`AppState::seq_spiegel`]). Steuerpfad,
/// einmal beim Bau des Zustands.
fn seq_spiegel_auf_dem_haufen() -> Box<[SeqSpiegel; SEQ_ADRESSEN]> {
    let mut alle = Vec::with_capacity(SEQ_ADRESSEN);
    alle.extend((0..SEQ_ADRESSEN).map(|_| SeqSpiegel::neu()));
    match alle.into_boxed_slice().try_into() {
        Ok(feld) => feld,
        // Unerreichbar: Die Liste hat genau `SEQ_ADRESSEN` Einträge.
        Err(_) => unreachable!("genau {SEQ_ADRESSEN} Sequenzer-Spiegel"),
    }
}

/// Die Grenzen des Brokers eines neuen Zustands: das aus diesem Rechner abgeleitete
/// Profil. Im Test-Build kann eine Probe für ihren Faden feste Grenzen verlangen
/// ([`mit_testgrenzen`]).
fn brokergrenzen() -> crate::ressourcen::Grenzen {
    #[cfg(test)]
    if let Some(grenzen) = TESTGRENZEN.with(std::cell::Cell::get) {
        return grenzen;
    }
    crate::ressourcen::performance_profile::current().limits()
}

#[cfg(test)]
thread_local! {
    /// Die Grenzen, die [`mit_testgrenzen`] für die Dauer seines Aufrufs auf diesem Faden setzt.
    static TESTGRENZEN: std::cell::Cell<Option<crate::ressourcen::Grenzen>> =
        const { std::cell::Cell::new(None) };
}

/// Test-Build: Was `bauen` an Zuständen baut, bekommt einen Broker mit `grenzen` statt mit denen
/// dieses Rechners — nur auf diesem Faden und nur während des Aufrufs. Für Proben, deren Urteil
/// an festen Einheiten hängt.
#[cfg(test)]
pub(crate) fn mit_testgrenzen<T>(
    grenzen: crate::ressourcen::Grenzen,
    bauen: impl FnOnce() -> T,
) -> T {
    /// Stellt den vorigen Wert auch dann zurück, wenn `bauen` an einer Zusicherung stirbt.
    struct Zurueck(Option<crate::ressourcen::Grenzen>);
    impl Drop for Zurueck {
        fn drop(&mut self) {
            TESTGRENZEN.with(|g| g.set(self.0));
        }
    }
    let _zurueck = Zurueck(TESTGRENZEN.with(|g| g.replace(Some(grenzen))));
    bauen()
}

/// Zustand, den sich alle HTTP- und WebSocket-Handler teilen.
pub struct AppState {
    pub(super) seq_kontext: super::seq_kontext::Register,
    /// Gerätewerte und `folgen` nach dem Schreiben eines gebundenen Projekts.
    pub(super) geraete_folger: super::ws::geraete_folger::Folger,
    /// Der Hörpegel des Studios und wohin er gemerkt wird.
    pub(super) hoerpegel: super::hoerpegel::Merker,
    pub(super) seq_transfer: super::seq_transfer::Registry,
    /// Ein Statusbild je Takt für alle Verbindungen.
    pub(super) status_bild: super::statusbild::Statusbild,
    pub(super) effektfolgen: super::effektfolgen::Register,
    pub(super) dateivorschau: Mutex<super::vorhoeren::VorhoerSpiegel>,
    /// Der Spiegel je Sequenzer: Platz 0 ist der globale, Platz 1 + i der von Deck i.
    /// Die Zuordnung macht [`Seqadresse::index`].
    ///
    /// Sechzehn Deck-Spiegel liegen hier auch dann, wenn kein Deck auf „Sequenzer"
    /// steht — anders als der `Sequenzer` selbst, der erst beim Umschalten entsteht.
    seq_spiegel: Box<[SeqSpiegel; SEQ_ADRESSEN]>,

    /// Letzte bestätigte Zeitlinienquittung je Adresse. Watch bündelt
    /// Änderungen für langsame Oberflächen; kein Verlauf und kein Planner.
    seq_zeitlinien: tokio::sync::watch::Sender<[Option<Event>; SEQ_ADRESSEN]>,

    /// Die Streamepoche des laufenden Planungsdienstes — die Zahl, gegen die [`Self::melde_seq_zeitlinie`] eine
    /// Erfolgsmeldung hält. `0` heisst: kein Dienst, keine Prüfung. Gesetzt beim Bau und in
    /// [`Self::tausche_audio`] vor dem Räumen der Zeitlinienstände; ein Atom, damit die Prüfung unter dem
    /// Watch-Schloss kein zweites Schloss braucht.
    seq_stream_epoche: AtomicU64,

    /// Zufälliges Token, neu bei jedem Engine-Start.
    ///
    /// Es wird in die selbst ausgelieferte `index.html` eingesetzt. Eine fremde
    /// Webseite kann es wegen der Same-Origin-Policy nicht auslesen — damit läuft
    /// Cross-Site-WebSocket-Hijacking ins Leere, selbst wenn der Port bekannt ist.
    pub token: String,

    /// Erlaubte Werte des `Origin`-Kopfes. Alles andere wird abgewiesen.
    pub allowed_origins: Vec<String>,

    /// Erlaubte Werte des `Host`-Kopfes, gegen DNS-Rebinding.
    pub allowed_hosts: Vec<String>,

    /// Startzeitpunkt, Grundlage der `uptimeMs`-Angabe.
    started: Instant,

    /// Fortlaufende Nummer je WebSocket-Verbindung. Nur zum Wiedererkennen
    /// in den Logs, keine Sicherheitsfunktion.
    next_session: AtomicU32,

    /// Ein [`VerbindungsPlatz`] zählt hoch und beim Fallen runter.
    ws_verbindungen: Arc<AtomicUsize>,

    /// Der Griff zum Audio-Thread. `None`, wenn die Ausgabe nicht startete.
    ///
    /// Die Engine läuft dann trotzdem und liefert die Oberfläche aus — sie sagt dort
    /// nur deutlich, warum kein Ton kommt.
    audio: RwLock<Option<AudioHandle>>,

    /// Ordnet das gemeinsame Senden an den Audio-Ring und Nachziehen des
    /// Steuerpfad-Spiegels über alle WebSocket-Verbindungen hinweg.
    ///
    /// Ohne diese Folge kann Verbindung A ihren Befehl zuerst in den Ring legen,
    /// Verbindung B danach ihren, B aber den Spiegel vor A ändern. Audio und Bericht
    /// enden dann in verschiedener Reihenfolge.
    audio_spiegel_folge: Mutex<()>,

    /// Ein letzter Rueckweg nur fuer Sample-Clips, kein Projekt-Snapshot.
    seq_clip_rueckweg: Mutex<Option<SeqClipRueckweg>>,

    /// Warum die Audio-Ausgabe nicht läuft, in Klartext für die Oberfläche.
    pub audio_fehler: Option<String>,

    /// Das Ergebnis des Startpults dieses Laufs. Ein eigener Weg und ausdrücklich nicht [`Self::audio_fehler`]: Der
    /// setzt in der Oberfläche „kein Audio“ und wird nie geräumt — ein Pult, das beim Start nicht lud, ist kein
    /// fehlender Ton.
    pub(crate) startpult: super::startpult::StartpultLage,

    /// Ob die Ausgabe genullt wird.
    ///
    /// Steht hier und nicht nur im Audio-Griff: Der Gerätewechsel baut einen
    /// zweiten Stream auf und braucht denselben Wert, und das `hello` muss
    /// ihn auch dann nennen können, wenn gar keine Ausgabe läuft. Ein
    /// schlichtes `bool` — er ändert sich zur Laufzeit nie.
    pub stumm: bool,

    /// Der dekodierte Track je Deck — derselbe Zeiger, den der Callback hält.
    ///
    /// `GeteilterTrack` ist ein `Arc<TrackPuffer>`. Ihn hier zu behalten kostet nichts
    /// ausser dem Zeiger und macht den Gerätewechsel billig: Der neue Callback bekommt
    /// dieselben Samples geschickt, statt die Datei ein zweites Mal zu dekodieren.
    deck_tracks: Mutex<[Option<crate::decode::GeteilterTrack>; MAX_KANAELE]>,

    /// Der Callback besitzt nur eine Momentaufnahme; dieser Griff behaelt Quelle,
    /// Planung und die sechs Cacheleihen fuer Seek, Loop und Geraetewechsel.
    deck_streams: Mutex<[Option<super::deck_stream::DeckStreamGriff>; MAX_KANAELE]>,

    /// Die geteilten Wartezähler je Deck: Der Callback schreibt, der Statusbericht
    /// liest. Sie gehören dem Deck und nicht der Quelle — ein Laden, ein Entladen
    /// und ein Neuaufbau des Geräts setzen die Lebensdauerzähler darin nicht zurück.
    deck_zaehler: [Arc<crate::ressourcen::pcm_stream::StreamZaehler>; MAX_KANAELE],

    /// Die fertige `.wfm`-Datei je Deck, oder `None`, wenn nichts geladen ist.
    ///
    /// Liegt im Arbeitsspeicher statt auf der Platte: ein Fünf-Minuten-Track braucht
    /// rund 400 KiB, und ein Cache-Verzeichnis müsste aufgeräumt, versioniert und gegen
    /// gleichzeitige Zugriffe abgesichert werden.
    ///
    /// `Arc<[u8]>`, damit der HTTP-Handler den Puffer herausreicht, ohne ihn
    /// zu kopieren und ohne den Mutex über das Senden zu halten.
    wellenformen: Mutex<[Option<Deckwelle>; MAX_KANAELE]>,

    ressourcen: crate::ressourcen::broker::Laufzeitbroker,

    /// Die laufenden Exporte: Ein Export gehört der Engine, nicht der Verbindung, die ihn bestellt hat. Das
    /// Verzeichnis führt Nummer, Art, Anteil, Sitzung und die Abbruchfahne je Export; ihre Ereignisse gehen an
    /// alle Verbindungen.
    exporte: super::ws::exporte::ExportRegister,

    /// Die laufende Master-Aufnahme, falls eine läuft.
    // Nur Steuerung: Start/Stop/Rollback sind ein Record-Lifecycle.
    // Status liest diesen Mutex nicht.
    // true: Aufnahmeabschluss vor Shutdown bestaetigt, weitere Starts gesperrt.
    aufnahme_folge: Mutex<bool>,
    aufnahme_kennung: AtomicU64,
    aufnahme: Mutex<Option<crate::aufnahme::Aufnahme>>,
    /// Der Rückweg für den Lese-Griff, wenn eine Aufnahme endet.
    aufnahme_rueckgabe: Mutex<Rueckkanal>,
    /// Die laufende Mikrofon-Aufnahme, falls eine läuft.
    ///
    /// Ein zweiter Griff neben dem ersten und kein gemeinsamer: Die beiden Ströme
    /// haben verschiedene Ringe, verschiedene Raten und verschiedene Kanalzahlen. Ein
    /// Feld für beide hiesse, sie irgendwo zusammenzurechnen.
    mikro_aufnahme: Mutex<Option<crate::aufnahme::Aufnahme>>,
    /// Der Rückweg für den Lese-Griff der Mikrofonaufnahme.
    ///
    /// Ein eigener Kanal, nicht der des Masters: Über einen gemeinsamen käme
    /// beim nächsten Start der falsche Ring zurück, und dann schriebe die
    /// Mikrofondatei die Summe mit.
    mikro_rueckgabe: Mutex<Rueckkanal>,
    /// Die laufende Aufnahme dessen, was andere Programme spielen. Sie läuft immer allein und hängt nicht am Ausgang.
    pub(super) rechner_aufnahme: Mutex<Option<super::rechneraufnahme::Rechneraufnahme>>,
    /// Der Abspielkopf des Schnitts: Renderer, Plan, Quellen, Epoche.
    pub schnitt: Mutex<SchnittSteuerung>,

    /// Der Zustand des automatischen Neuaufbaus.
    ///
    /// Ein `Mutex` und keine Atomics: Drei Werte, die zusammen gelten — Zähler,
    /// Grund und Zeitpunkt. Getrennte Atomics liessen einen Bericht zu, in dem der
    /// Zähler schon zurückgesetzt und der Grund noch der alte ist.
    neuaufbau: Mutex<super::neuaufbau::Lage>,

    /// Was in den Decks liegt — dieselben Angaben wie im `trackLoaded`-Ereignis.
    ///
    /// Ohne das kennt eine Oberfläche, die sich später verbindet, den laufenden
    /// Track nicht: Sie hat das Ereignis nie gesehen.
    ///
    /// Nicht im Statusbericht: Der käme zehnmal je Sekunde und trüge jedes Mal
    /// denselben Dateinamen mit.
    track_infos: Mutex<[Option<super::protocol::TrackInfo>; MAX_KANAELE]>,
    /// Der Bibliothekspfad dessen, was im Deck liegt — vereinheitlicht.
    ///
    /// `TrackInfo` trägt ihn bewusst nicht: Die Oberfläche soll den Pfad
    /// nicht brauchen. Die Engine schon — sie muss wissen, unter welchem
    /// Schlüssel eine gesetzte Marke gemerkt wird.
    deck_pfade: Mutex<[Option<String>; MAX_KANAELE]>,
    /// Die titelgebundenen Marken des Titels je Deck — ein Spiegel, keine zweite
    /// Wahrheit: Er wird beim Laden aus der Bibliothek gefüllt und nach jedem
    /// `titelMarke` für jedes Deck mit demselben Pfad erneuert. Steuerpfad; der
    /// Callback kennt ihn nicht.
    titel_marken: Mutex<[Vec<crate::bibliothek::TitelMarke>; MAX_KANAELE]>,

    /// Welche Belegung dieses Decks die neueste ist.
    ///
    /// Jede Absichtsänderung zählt hier eine Zahl hoch. Ein Ladevorgang merkt sich
    /// seine beim Start und legt sein Ergebnis nur an, wenn die Zahl noch seine ist.
    deck_generation: [AtomicU64; MAX_KANAELE],
    /// Das Schloss, unter dem eine Belegung angewandt wird.
    ///
    /// Die Generation allein macht das Fenster nur klein, nicht zu: Zwischen
    /// „meine Zahl gilt noch" und dem letzten geschriebenen Feld liegen
    /// Mikrosekunden, in denen ein `unloadTrack` von einer anderen
    /// Verbindung dazwischenkommen kann — der Ladevorgang schriebe seinen
    /// Track dann hinter das Entladen. Unter diesem Schloss stehen
    /// beide Seiten: das Prüfen-und-Anlegen in `lade_track` und das
    /// Hochzählen-und-Vergessen in [`Self::vergiss_track`].
    deck_belegung: [Mutex<()>; MAX_KANAELE],

    /// Die Track-Bibliothek.
    ///
    /// Wird beim Start einmal von der Platte gelesen und dann hier gehalten.
    /// Sie bei jedem Suchbefehl neu einzulesen hiesse, zwanzigtausend Einträge
    /// JSON zu parsen, während jemand tippt.
    bibliothek: Arc<Mutex<crate::bibliothek::Bibliothek>>,
    /// Ein Schreiber je Datei.
    ///
    /// Die Bibliothek wird ausserhalb ihres eigenen Schlosses geschrieben; ohne diese
    /// Folge koennten zwei Speicherungen gleichzeitig loslaufen.
    bib_schreiber: Arc<Mutex<()>>,
    bib_wartet: Arc<AtomicBool>,
    /// Warum die Marken noch nicht auf der Platte sind; `None`, sobald wieder geschrieben ist.
    bib_offen: Arc<Mutex<Option<String>>>,

    /// Die Wurzeln, unter denen ein Client Dateien lesen darf und die aus der
    /// Umgebung stammen: `HADES_MUSIK` (falls gesetzt), der Datenordner,
    /// der Aufnahmeordner und der Klangordner der Oberfläche. Daten und
    /// Aufnahmen sind nicht derselbe Ordner — siehe
    /// [`wurzeln_aus_umgebung`].
    ///
    /// Einmal beim Start gelesen, nicht bei jeder Prüfung.
    wurzeln: Mutex<Vec<PathBuf>>,

    /// Gemerkt, weil jede Bibliotheksantwort dieselbe Ordnung tragen
    /// soll: Wer einen Track bewertet, will die Liste nicht neu sortiert
    /// vorfinden. Ein Zustand fuer alle Verbindungen — bei einer Oberflaeche
    /// ist das dasselbe, bei zweien uebernimmt die zweite die Ordnung der
    /// ersten. Das ist der Preis dafuer, dass die Ordnung nicht in jedem
    /// Befehl mitreisen muss.
    bib_sortierung: Mutex<(crate::bibliothek::Sortierung, bool)>,
    /// Der Effekt-Slot am Master, gespiegelt für den Bericht.
    effekt: Mutex<crate::server::protocol::EffektBericht>,
    /// Der Insert-Slot je Kanal, gespiegelt wie die Mischung.
    ///
    /// Im Spiegel und nicht im Callback: Der fuehrt nur geglaettete
    /// Faktoren, und der Bericht soll sagen, was gewuenscht ist.
    kanal_effekt: Mutex<[crate::server::protocol::KanalEffektBericht; MAX_KANAELE]>,
    /// Anker und Beat-Abstand je Deck, in Sekunden — das Ergebnis der Analyse.
    ///
    /// Wird gebraucht, um aus „vier Beats" eine Frame-Länge zu machen. Der
    /// Callback rechnet das nicht selbst: Er bekommt fertige Frame-Grenzen.
    beatgrids: Mutex<[Option<(f64, f64)>; MAX_KANAELE]>,

    /// Festgehalten beim Auslösen, nicht laufend nachgerechnet: Die
    /// Grenzen der Schleife liegen fest, also darf eine spätere Änderung
    /// am Gesamttempo ihre Beschriftung nicht umdeuten.
    loop_basis: Mutex<[Option<super::protocol::Loopbasis>; MAX_KANAELE]>,

    /// Die Hotcues je Deck, als Position in Sekunden.
    ///
    /// Bewusst im Steuer-Pfad: Der Callback braucht die Liste nie. Er bekommt beim
    /// Sprung nur eine Zielposition — genau denselben Befehl wie bei jedem anderen
    /// Seek.
    hotcues: Mutex<[[Option<f64>; ANZAHL_HOTCUES]; MAX_KANAELE]>,
    /// Der Cue-Punkt je Deck in Sekunden, `None`: der Trackanfang. Wie die Hotcues im Steuerpfad — der
    /// Callback bekommt nur das Ziel des Rücksprungs ([`AudioBefehl::DeckStopBei`]).
    cue_punkte: Mutex<[Option<f64>; MAX_KANAELE]>,
    /// Ob der Cue-Knopf eines Decks gerade gehalten wird und das Deck vom Cue-Punkt spielt. Erst nach der
    /// Annahme des Befehls gesetzt (`Nachtrag::CueHalten`).
    cue_haelt: [AtomicBool; MAX_KANAELE],
    /// Welche Sitzung den Cue-Knopf haelt, 0: keine ausgewiesene. Mit `cue_haelt` gesetzt und geloescht; reisst
    /// diese Verbindung ab, laesst der Steuerpfad los (`ws::cue_loslassen`).
    cue_halter: [AtomicU32; MAX_KANAELE],
    /// Welche Sitzung welchen Griff hält.
    pub(super) griffhalter: super::griffe::Griffhalter,
    /// Welche Decks am Stück hängen.
    pub(super) am_stueck: super::deckstueck::AmStueck,

    /// Was an den Reglern steht — gespiegelt, weil der Statusbericht es nicht trägt.
    ///
    /// Dieselbe Überlegung wie bei `track_infos`: Eine Oberfläche, die sich später
    /// verbindet, hat die Befehle nie gesehen. Ohne diesen Spiegel kennte sie die
    /// laufende Mischung nicht.
    mischung: Mutex<Mischung>,

    /// Zählt jede Änderung an der Mischung hoch.
    ///
    /// Damit erkennt jede offene Verbindung, ob sie den neuen Stand schon geschickt
    /// hat.
    mischung_stand: AtomicU32,
    /// Wer die Mischung und die Decks gestellt hat — Steuerpfad, der Callback kennt es
    /// nicht.
    urheber: super::urheber::Urheberbuch,

    /// Zählt jede Änderung an dem, was in den Decks liegt.
    track_stand: AtomicU32,

    /// Zählt jedes Ablegen einer Wellenform hoch.
    ///
    /// Wandert als `?v=` in die URL. Ohne das zeigt der Browser beim zweiten
    /// Track im selben Deck die zwischengespeicherte erste Wellenform — und
    /// das sähe aus wie ein Fehler in der Analyse.
    wellenform_stand: AtomicU32,

    /// Welches Deck beim Sync das Tempo vorgibt. `None` heisst: keins gewaehlt.
    ///
    /// Ein benannter Master statt „das jeweils andere Deck“: Bei zwei Decks waere
    /// beides gleichwertig, aber nur ein benannter Master bleibt richtig, wenn beide
    /// laufen und eines davon fuehren soll.
    sync_master: Mutex<Option<DeckId>>,
    /// Zuletzt erfolgreich in den Audio-Ring eingereihter Tempofaktor je Deck.
    ///
    /// Der Status zeigt weiterhin ausschliesslich die bestaetigte Callback- Telemetrie.
    /// Dieser kleine Steuerpfad-Spiegel schliesst eine andere Luecke: Zwei unmittelbar
    /// aufeinanderfolgende Befehle muessen auf dem zuerst befohlenen Wert rechnen
    /// koennen, bevor der naechste Callback ihn zurueckmeldet.
    pitch_ziel: [AtomicU64; MAX_KANAELE],
    /// Der Neuaufbau liest ihn statt der Telemetrie, die dem Ring nachläuft. Der Audiocallback liest dieses Feld nie.
    laeuft_ziel: [AtomicU8; MAX_KANAELE],
    /// Monotone Nummer des zuletzt angenommenen Transportauftrags. Null: keiner.
    lauf_wunsch_nummer: [AtomicU64; MAX_KANAELE],
    #[cfg(test)]
    laeuft_ziel_ignorieren: std::sync::atomic::AtomicBool,
    #[cfg(test)]
    mithoeren_ohne_neuverbinden: std::sync::atomic::AtomicBool,
    /// Ob Key-Lock je Deck an ist, gespiegelt für den Bericht.
    keylock: [AtomicBool; MAX_KANAELE],

    /// Welche Decks dauerhaft auf der Phase des Masters gehalten werden.
    ///
    /// Getrennt vom einmaligen `syncPhase`, weil es zwei verschiedene Wuensche
    /// sind: „einmal geradeziehen“ und „geradezogen halten“.
    sync_dauer: Mutex<[bool; MAX_KANAELE]>,

    /// Welche Decks dem Gesamttempo folgen.
    ///
    /// Getrennt vom Sync-Bezug, weil es zwei verschiedene Wuensche sind: „an einem
    /// anderen Deck haengen“ und „am gemeinsamen Tempo haengen“.
    folgt_tempo: [AtomicBool; MAX_KANAELE],

    /// Laufende Phasenkorrekturen je Deck.
    ///
    /// Eine Phasenkorrektur ist ein zeitweiliger Tempoversatz: Das Deck laeuft eine
    /// Beat-Laenge lang ein paar Promille schneller und ist danach auf Linie. Danach
    /// muss der alte Pitch zurueck — sonst laeuft es fuer immer daneben.
    sync_korrektur: Mutex<[Option<Korrektur>; MAX_KANAELE]>,

    /// Ob gerade eine Stapelanalyse laeuft.
    ///
    /// Engineweit, nicht je Verbindung. Der Stapel schreibt in die eine Bibliothek
    /// und dekodiert dabei minutenlang; zwei Laeufe wuerden dieselben Dateien doppelt
    /// lesen und sich beim Speichern gegenseitig ueberholen.
    stapel_laeuft: AtomicBool,
    stapel_stand: Mutex<crate::server::protocol::BibliothekAnalyseStand>,

    /// Bitte an den laufenden Stapel, nach dem naechsten Track aufzuhoeren.
    ///
    /// Ein eigenes Flag statt eines Kanals: Der Stapel laeuft auf einem
    /// Blocking-Thread und kann nicht auf einen Empfang warten. Er liest
    /// diese Zahl zwischen zwei Tracks — oefter waere sinnlos, denn ein
    /// angefangener Decode laesst sich nicht in der Mitte abbrechen.
    stapel_abbruch: AtomicBool,
    /// Der dritte Auslöser fürs Herunterfahren, neben Fensterschluss und Strg+C.
    ///
    /// Wer die Oberfläche im Browser bedient, hat weder das eine noch das andere: Das
    /// Anwendungsfenster ist gar nicht offen, und Strg+C setzt voraus, dass man die
    /// Konsole der Engine findet.
    ///
    /// `Notify` statt `oneshot`, weil `AppState` hinter einem `Arc` liegt und von
    /// `&self` aus ausgelöst wird: Ein `oneshot::Sender` müsste dafür erst aus einem
    /// Mutex herausgenommen werden.
    beenden: tokio::sync::Notify,
    pub(crate) vergleiche: super::vergleich::Register,
    /// Die gewählte Stimme je Sequenzeradresse und was jede Oberfläche davon zeigt.
    /// Ansichtszustand im Steuerpfad; der Callback sieht ihn nie.
    pub(crate) stimmwahl: super::stimmwahl::Stimmwahlbuch,
}

/// Ein laufender, zeitweiliger Tempoversatz.
#[derive(Debug, Clone, Copy)]
struct Korrektur {
    /// Der Pitch, auf den nach Ablauf zurueckgestellt wird.
    grundpitch: f64,
    /// Wann die Korrektur endet.
    bis: Instant,
}

/// Der eine Schreibweg der Bibliothek: erst die Reihenfolge, dann unter ihrem Schloss serialisieren, dann ohne es schreiben.
///
/// `wartet` fällt, bevor serialisiert wird.
fn schreibe_bibliothek(
    bestand: &Mutex<crate::bibliothek::Bibliothek>,
    ordnung: &Mutex<()>,
    wartet: &AtomicBool,
    offen: &Mutex<Option<String>>,
    schreiber: impl FnOnce(&std::path::Path, &str) -> Result<(), String>,
) -> Result<(), String> {
    let _ordnung = ordnung
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    let wartete = wartet.swap(false, Ordering::AcqRel);
    let ergebnis = crate::bibliothek::als_text(
        &bestand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner()),
    )
    .and_then(|(pfad, text)| schreiber(&pfad, &text));
    match &ergebnis {
        // Jeder geglückte Schreiber nimmt auch die Marken mit, gleich wer ihn rief.
        Ok(()) => *offen.lock().unwrap_or_else(|v| v.into_inner()) = None,
        // Was wartete, wartet weiter: Sonst hielte auch das Programmende die Marken für geschrieben.
        Err(_) if wartete => wartet.store(true, Ordering::Release),
        Err(_) => {}
    }
    ergebnis
}

/// Wie lange nach dem wievielten Fehlschlag gewartet wird, bis die Marken noch einmal geschrieben werden.
fn marken_pause(fehlschlaege: u32) -> std::time::Duration {
    std::time::Duration::from_secs(match fehlschlaege {
        0 | 1 => 2,
        2 => 10,
        _ => 30,
    })
}

/// Schreibt, was wartet, und gibt nicht auf: Ein Virenscanner oder ein Sicherungsprogramm gibt die Datei meist nach
/// Sekunden frei.
fn schreibe_marken(
    bestand: &Mutex<crate::bibliothek::Bibliothek>,
    ordnung: &Mutex<()>,
    wartet: &AtomicBool,
    offen: &Mutex<Option<String>>,
    mut schreiber: impl FnMut(&std::path::Path, &str) -> Result<(), String>,
    pause: impl Fn(u32) -> std::time::Duration,
) {
    let mut fehlschlaege = 0u32;
    while wartet.load(Ordering::Acquire) {
        let Err(e) = schreibe_bibliothek(bestand, ordnung, wartet, offen, &mut schreiber) else {
            if fehlschlaege > 0 {
                tracing::info!(fehlschlaege, "Marken doch noch gespeichert");
            }
            return;
        };
        fehlschlaege = fehlschlaege.saturating_add(1);
        tracing::warn!(fehler = %e, fehlschlaege, "Marken nicht gespeichert");
        *offen.lock().unwrap_or_else(|v| v.into_inner()) = Some(markensatz(&e));
        std::thread::sleep(pause(fehlschlaege));
    }
}

fn markensatz(grund: &str) -> String {
    format!("Hotcues noch nicht gespeichert, ich versuche es weiter. Grund: {grund}")
}

/// Liest `HADES_MUSIK`, den Datenordner (`HADES_DATEN`, sonst `daten/`) und
/// den Aufnahmeordner (`HADES_AUFNAHMEN`, sonst `aufnahmen/`) — genau einmal,
/// beim Anlegen des Zustands.
fn wurzeln_aus_umgebung() -> Vec<PathBuf> {
    let mut wurzeln = Vec::new();
    if let Some(m) = std::env::var_os("HADES_MUSIK") {
        wurzeln.push(PathBuf::from(m));
    }
    // Der Datenordner - dort liegen Bibliothek, Projekte und Schnitte.
    wurzeln.push(crate::orte::daten());
    // Der Aufnahmeordner - ein anderer Ordner als der Datenordner.
    wurzeln.push(super::aufnahmen::ordner());
    // Die Übungsstimme der Klangvorschau (`ui/js/klangprobe.js`) liegt bei der Oberfläche.
    wurzeln.push(crate::orte::ui().join("klang"));
    wurzeln
}

/// Prüft beide Namen, bevor irgendeine Datei entsteht.
///
/// Die Reihenfolge ist die ganze Zusicherung: Erst wenn `mein-set.wav` und
/// `mein-set-mikro.wav` frei sind, wird die erste angelegt. Sonst stünde nach der
/// Absage schon eine halbe Aufnahme da.
pub(crate) fn pruefe_beide_frei(
    pfad: &std::path::Path,
    quelle: crate::server::protocol::Aufnahmequelle,
) -> Result<(), String> {
    if quelle.mit_master() {
        pruefe_frei(pfad)?;
    }
    if quelle.mit_mikrofon() {
        pruefe_frei(&crate::aufnahme::mikro_pfad(pfad))?;
    }
    if quelle.mit_rechner() {
        pruefe_frei(&crate::aufnahme::rechner_pfad(pfad))?;
    }
    Ok(())
}

/// Weist ab, wenn es die Datei schon gibt.
///
/// Steht an einer Stelle, weil zwei Namen geprüft werden: `mein-set.wav` und
/// `mein-set-mikro.wav`.
fn pruefe_frei(pfad: &std::path::Path) -> Result<(), String> {
    if pfad.exists() {
        return Err(format!(
            "{} gibt es schon — bitte einen anderen Namen wählen",
            pfad.file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_else(|| pfad.display().to_string())
        ));
    }
    Ok(())
}

/// Nimmt heraus, was im Halter liegt — und gibt das Schloss sofort zurück.
///
/// `Aufnahme::beende` (und ebenso ihr `Drop`) wartet per `join` auf den
/// Schreib-Thread; passiert das unter dem Schloss, wartet jeder mit, der dasselbe
/// Schloss braucht — hier der Statusbericht, und der kommt zehnmal je Sekunde.
fn nimm_heraus<T>(halter: &Mutex<Option<T>>) -> Option<T> {
    halter
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .take()
}

/// Wirft jeden Lese-Griff weg, der in einem Rückkanal liegt, und zählt sie.
///
/// Die gemeinsame Hälfte von [`AppState::leere_aufnahme_rueckkanal`] (beide
/// Kanäle, beim Tausch des Audio-Griffs) und
/// [`AppState::leere_mikro_rueckkanal`] (nur der Eingang, beim
/// Mikrofonwechsel). Warum das überhaupt sein muss, steht dort.
fn leere_rueckkanal(rueckkanal: &Mutex<Rueckkanal>) -> usize {
    let kanal = rueckkanal
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    let mut weg = 0usize;
    while let Ok(alt) = kanal.1.try_recv() {
        drop(alt);
        weg += 1;
    }
    weg
}

/// Holt den Lese-Griff eines Aufnahme-Rings und den passenden Rückweg.
///
/// Der Griff wandert und kommt zurück. Der Ringbuffer selbst bleibt über die
/// ganze Laufzeit derselbe — ihn beim Start auszutauschen hiesse, den alten im
/// Callback fallen zu lassen, und ein `drop` dort ruft den Allokator.
fn hole_lesegriff(
    platz: &mut Option<rtrb::Consumer<f32>>,
    rueckkanal: &Mutex<Rueckkanal>,
    an: &AtomicBool,
    grenze: &crate::audio::AufnahmeGrenze,
) -> Option<(
    rtrb::Consumer<f32>,
    std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
)> {
    // Nur ein abgeschlossener alter Take darf seinen Ring zurueckgeben.
    // Lifecycle-Singleflight verhindert einen weiteren Start/Stop dazwischen.
    if an.load(Ordering::SeqCst) || !grenze.warte_auf_ruhe(std::time::Instant::now()) {
        return None;
    }
    let kanal = rueckkanal
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    if platz.is_none() {
        // Start/Stop sind durch die Lifecyclefolge serialisiert. Der Griff
        // kommt nach dem wirklichen Join oder einem fehlgeschlagenen Aufbau
        // aus dem vorhandenen Rueckkanal; kein zweiter Ring wird angelegt.
        *platz = kanal.1.recv_timeout(std::time::Duration::from_secs(2)).ok();
    }
    let mut empfaenger = platz.take()?;
    // Ein gestorbener Writer kann spaetere Werte seines alten Takes behalten. Nach
    // Producerquiete gehoeren diese ausschliesslich zum beendeten Take; nie in die
    // neue WAV uebertragen.
    while empfaenger.pop().is_ok() {}
    Some((empfaenger, kanal.0.clone()))
}

impl AppState {
    /// Eine vorhandene Reglerabbildung verwendet dieselben Feldnamen für jede Sampleradresse.
    pub fn seq_mischung(&self, adresse: Seqadresse) -> Mischung {
        match adresse {
            Seqadresse::Global => self.mischung(),
            Seqadresse::Deck(_) => self.seq(adresse).seq_kanalzug().mischung(),
        }
    }

    /// Erst nach angenommenem Audiobefehl; Pultfelder bleiben außerhalb des Samplerblocks.
    pub fn spiegle_seq_mischung(&self, adresse: Seqadresse, aenderung: impl FnOnce(&mut Mischung)) {
        match adresse {
            Seqadresse::Global => self.spiegle(aenderung),
            Seqadresse::Deck(_) => {
                let mut halter = self
                    .seq(adresse)
                    .seq_kanalzug
                    .lock()
                    .unwrap_or_else(|v| v.into_inner());
                let mut m = halter.mischung();
                aenderung(&mut m);
                *halter = SeqKanalzug::aus_mischung(&m);
            }
        }
    }

    /// Der Spiegel des angesprochenen Sequenzers.
    ///
    /// Die Adresse steht am Aufruf, nicht in einem Modus. Wer den globalen meint,
    /// sagt [`Seqadresse::Global`].
    pub fn seq(&self, welcher: Seqadresse) -> &SeqSpiegel {
        &self.seq_spiegel[welcher.index()]
    }

    /// Hält die Spuren aller laufenden Sequenzer zusammen unter [`SPUREN_GESAMT_MAX`].
    ///
    /// Gezählt werden der globale Sequenzer und jedes aktive Deck, das auf „Sequenzer“ steht. Für
    /// `adresse` zählt statt ihres Spiegels `anzahl`: die Zahl, die gleich gelten soll.
    pub fn pruefe_spuren_gesamt(&self, adresse: Seqadresse, anzahl: usize) -> Result<(), String> {
        let inhalte = self.deck_inhalte();
        let mut gesamt = 0usize;
        for kandidat in std::iter::once(Seqadresse::Global).chain(
            DeckId::alle()
                .into_iter()
                .filter(|d| {
                    d.index() < self.aktive_kanaele()
                        && inhalte[d.index()] == crate::server::protocol::Deckinhalt::Sequenzer
                })
                .map(Seqadresse::Deck),
        ) {
            if kandidat != adresse {
                gesamt += usize::from(self.seq(kandidat).seq_stimmen());
            }
        }
        gesamt += anzahl;
        if gesamt > SPUREN_GESAMT_MAX {
            return Err(format!(
                "Zusammen höchstens {SPUREN_GESAMT_MAX} Spuren in allen Sequenzern — mit {anzahl} \
                 hier wären es {gesamt}. Erst eine andere Sequenzerspur abschalten."
            ));
        }
        Ok(())
    }

    pub(crate) fn seq_clip_rueckweg(&self) -> Option<SeqClipRueckweg> {
        self.seq_clip_rueckweg
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .clone()
    }

    /// Ersetzt den einen globalen Clip-Rueckweg; der alte Wert faellt nach
    /// dem Freigeben des Mutex beim Aufrufer.
    pub(crate) fn setze_seq_clip_rueckweg(
        &self,
        neu: Option<SeqClipRueckweg>,
    ) -> Option<SeqClipRueckweg> {
        let mut halter = self
            .seq_clip_rueckweg
            .lock()
            .unwrap_or_else(|v| v.into_inner());
        std::mem::replace(&mut *halter, neu)
    }

    pub(crate) fn nimm_seq_clip_rueckweg(&self, kennung: &str) -> Option<SeqClipRueckweg> {
        let mut halter = self
            .seq_clip_rueckweg
            .lock()
            .unwrap_or_else(|v| v.into_inner());
        if halter.as_ref().is_some_and(|r| r.kennung == kennung) {
            halter.take()
        } else {
            None
        }
    }

    /// Baut den Zustand für eine Engine, die auf `addr` lauscht.
    ///
    /// `stumm` ist der Stand des Schalters aus `HADES_STUMM`. Er wird hier
    /// festgehalten, weil ihn zwei Stellen später brauchen: das `hello` und der
    /// Gerätewechsel.
    pub fn mit_audio(
        addr: &str,
        audio: Option<AudioHandle>,
        audio_fehler: Option<String>,
        stumm: bool,
    ) -> Result<Arc<Self>, StateError> {
        let seq_stream_epoche = stream_epoche_von(audio.as_ref());
        Ok(Arc::new(Self {
            token: zufalls_token()?,
            allowed_origins: vec![format!("http://{addr}")],
            allowed_hosts: vec![addr.to_string()],
            started: Instant::now(),
            next_session: AtomicU32::new(1),
            ws_verbindungen: Arc::new(AtomicUsize::new(0)),
            audio: RwLock::new(audio),
            audio_spiegel_folge: Mutex::new(()),
            seq_clip_rueckweg: Mutex::new(None),
            dateivorschau: Mutex::new(Default::default()),
            audio_fehler,
            startpult: Default::default(),
            stumm,
            deck_tracks: Mutex::new([const { None }; MAX_KANAELE]),
            deck_streams: Mutex::new([const { None }; MAX_KANAELE]),
            deck_zaehler: std::array::from_fn(|_| Arc::new(Default::default())),
            wellenformen: Mutex::new([const { None }; MAX_KANAELE]),
            hotcues: Mutex::new([[None; ANZAHL_HOTCUES]; MAX_KANAELE]),
            cue_punkte: Mutex::new([None; MAX_KANAELE]),
            cue_haelt: [const { AtomicBool::new(false) }; MAX_KANAELE],
            cue_halter: [const { AtomicU32::new(0) }; MAX_KANAELE],
            griffhalter: super::griffe::Griffhalter::neu(),
            am_stueck: super::deckstueck::AmStueck::neu(),
            beatgrids: Mutex::new([None; MAX_KANAELE]),
            loop_basis: Mutex::new([None; MAX_KANAELE]),
            track_infos: Mutex::new([const { None }; MAX_KANAELE]),
            deck_pfade: Mutex::new([const { None }; MAX_KANAELE]),
            titel_marken: Mutex::new([const { Vec::new() }; MAX_KANAELE]),
            // Beide bei null: Vor dem ersten Befehl gibt es keine Absicht, die eine ältere
            // überholen könnte.
            deck_generation: [const { AtomicU64::new(0) }; MAX_KANAELE],
            deck_belegung: [const { Mutex::new(()) }; MAX_KANAELE],
            // Einmal beim Start von der Platte. Fehlt die Datei, ist sie leer.
            bibliothek: Arc::new(Mutex::new(crate::bibliothek::lade())),
            bib_schreiber: Arc::new(Mutex::new(())),
            bib_wartet: Arc::new(AtomicBool::new(false)),
            bib_offen: Arc::default(),
            wurzeln: Mutex::new(wurzeln_aus_umgebung()),
            seq_spiegel: seq_spiegel_auf_dem_haufen(),
            seq_kontext: super::seq_kontext::Register::default(),
            geraete_folger: super::ws::geraete_folger::Folger::default(),
            hoerpegel: super::hoerpegel::Merker::default(),
            seq_transfer: super::seq_transfer::Registry::default(),
            status_bild: super::statusbild::Statusbild::default(),
            effektfolgen: super::effektfolgen::Register::default(),
            seq_zeitlinien: tokio::sync::watch::channel(std::array::from_fn(|_| None)).0,
            seq_stream_epoche: AtomicU64::new(seq_stream_epoche),
            bib_sortierung: Mutex::new((crate::bibliothek::Sortierung::Name, false)),
            kanal_effekt: Mutex::new(
                [crate::server::protocol::KanalEffektBericht::default(); MAX_KANAELE],
            ),
            // Echo auf Send 0: Der Effekt ist da, tut aber nichts, bis jemand ihn aufzieht (die Vorgabe steht an
            // einer Stelle, `EffektBericht::default`).
            effekt: Mutex::new(crate::server::protocol::EffektBericht::default()),
            // Die Vorgabe stammt aus denselben Konstanten wie der Mixer.
            mischung: Mutex::new(Mischung::default()),
            mischung_stand: AtomicU32::new(0),
            vergleiche: super::vergleich::Register::default(),
            stimmwahl: super::stimmwahl::Stimmwahlbuch::neu(),
            urheber: super::urheber::Urheberbuch::neu(),
            track_stand: AtomicU32::new(0),
            ressourcen: crate::ressourcen::broker::Laufzeitbroker::neu(brokergrenzen())
                .expect("das abgeleitete Maschinenprofil ist gueltig"),
            exporte: super::ws::exporte::ExportRegister::neu(),
            aufnahme_folge: Mutex::new(false),
            aufnahme_kennung: AtomicU64::new(0),
            aufnahme: Mutex::new(None),
            aufnahme_rueckgabe: Mutex::new(std::sync::mpsc::channel()),
            mikro_aufnahme: Mutex::new(None),
            mikro_rueckgabe: Mutex::new(std::sync::mpsc::channel()),
            rechner_aufnahme: Mutex::new(None),
            schnitt: Mutex::new(SchnittSteuerung::default()),
            neuaufbau: Mutex::new(super::neuaufbau::Lage::default()),
            wellenform_stand: AtomicU32::new(0),
            sync_master: Mutex::new(None),
            pitch_ziel: [const { AtomicU64::new(1.0_f64.to_bits()) }; MAX_KANAELE],
            laeuft_ziel: [const { AtomicU8::new(0) }; MAX_KANAELE],
            lauf_wunsch_nummer: [const { AtomicU64::new(0) }; MAX_KANAELE],
            #[cfg(test)]
            laeuft_ziel_ignorieren: std::sync::atomic::AtomicBool::new(false),
            #[cfg(test)]
            mithoeren_ohne_neuverbinden: std::sync::atomic::AtomicBool::new(false),
            keylock: [const { AtomicBool::new(false) }; MAX_KANAELE],
            sync_dauer: Mutex::new([false; MAX_KANAELE]),
            folgt_tempo: [const { AtomicBool::new(false) }; MAX_KANAELE],
            sync_korrektur: Mutex::new([None; MAX_KANAELE]),
            stapel_laeuft: AtomicBool::new(false),
            stapel_stand: Mutex::new(crate::server::protocol::BibliothekAnalyseStand::default()),
            stapel_abbruch: AtomicBool::new(false),
            beenden: tokio::sync::Notify::new(),
        }))
    }

    /// Der Abspielkopf des Schnitts für den Bericht — `None`, solange keine Fläche
    /// geladen ist. Position und Epoche kommen aus den Atomics des Spielers, Länge und
    /// Taktmassstab aus der Steuerung.
    fn schnitt_status(&self, handle: &AudioHandle) -> Option<SchnittStatus> {
        let s = self.schnitt.lock().ok()?;
        s.plan.as_ref()?;
        let stand = &handle.schnitt_stand;
        let befehl_nummer = stand.befehl_angewendet.load(Ordering::Acquire);
        let pcm_epoche = stand.epoche_gespielt.load(Ordering::Relaxed);
        let frame = stand.pos.load(Ordering::Relaxed);
        // Die Kausalkette der Änderungen: Atomics, vom Callback und vom Renderer-Thread
        // geschrieben. `i64::MIN`/`MAX` und eine Null der Latenz heissen „noch nie
        // gemessen" — dann fehlt das Feld.
        let bloecke = |frames: i64| frames as f64 / crate::audio::schnitt::BLOCK_FRAMES as f64;
        // Die Eimer der Latenzverteilung kommen nach `aenderungen` (dieselbe Regel, Summe
        // >=).
        let aenderungen = stand.aenderungen.load(Ordering::Acquire);
        let zusammengefasst = stand.aenderungen_zusammengefasst.load(Ordering::Acquire);
        let verloren = stand.aenderungen_verloren.load(Ordering::Acquire);
        let angenommen = stand.aenderungen_angenommen.load(Ordering::Acquire);
        let latenz_eimer: [u64; crate::audio::schnitt::LATENZ_EIMER] =
            std::array::from_fn(|i| stand.latenz_eimer[i].load(Ordering::Relaxed));
        let latenz_max_us = stand.latenz_max_us.load(Ordering::Relaxed);
        let kette = SchnittKausalkette {
            plan_queue_laenge: stand.plan_queue_laenge.load(Ordering::Relaxed),
            plan_queue_bytes: stand.plan_queue_bytes.load(Ordering::Relaxed),
            plan_queue_spitze: stand.plan_queue_spitze.load(Ordering::Relaxed),
            plan_queue_bytes_spitze: stand.plan_queue_bytes_spitze.load(Ordering::Relaxed),
            plaene_ueberholt: stand.plaene_ueberholt.load(Ordering::Relaxed),
            epoche_angefordert: stand.epoche_angefordert.load(Ordering::Relaxed),
            plan_gueltig_ab: stand.plan_gueltig_ab.load(Ordering::Relaxed),
            epoche_vorbereitet: stand.epoche_vorbereitet.load(Ordering::Relaxed),
            plan_fertig_bis: stand.plan_fertig_bis.load(Ordering::Relaxed),
            epoche_angewendet: stand.epoche_gespielt.load(Ordering::Relaxed),
            vorlauf_bloecke: match stand.vorlauf_frames.load(Ordering::Relaxed) {
                i64::MIN => None,
                f => Some(bloecke(f)),
            },
            vorlauf_bloecke_min: match stand.vorlauf_frames_min.load(Ordering::Relaxed) {
                i64::MAX => None,
                f => Some(bloecke(f)),
            },
            aenderungen,
            aenderungen_angenommen: angenommen,
            aenderungen_zusammengefasst: zusammengefasst,
            aenderungen_verloren: verloren,
            aenderung_latenz_eimer: latenz_eimer,
            aenderung_latenz_ms: if aenderungen > 0 {
                Some(stand.latenz_letzt_us.load(Ordering::Relaxed) as f64 / 1000.0)
            } else {
                None
            },
            aenderung_latenz_max_ms: if latenz_max_us > 0 {
                Some(latenz_max_us as f64 / 1000.0)
            } else {
                None
            },
            unterlauf_anfang: stand.unterlauf_anfang.load(Ordering::Relaxed),
            unterlauf_spaet: stand.unterlauf_spaet.load(Ordering::Acquire),
        };
        // Wer den Pegel jeder Spur schreibt, und was klingt: an der Stelle des Kopfes, aus dem geprüften Auftrag
        // der laufenden Fläche — mit derselben Funktion wie Bounce und Abspielkopf.
        let spuren = if !s
            .annahme
            .is_some_and(|a| a.pcm_passt(handle.stream_generation(), befehl_nummer, pcm_epoche))
        {
            SchnittSpurStaende::default()
        } else {
            s.quellen
                .values()
                .find_map(|basis| {
                    if let crate::schnitt_spieler::Quellbasis::Arrangement { pack, .. } = basis {
                        Some(SchnittSpurStaende::aus(pack.pegelbericht.werte(frame).map(
                            |(spur, w)| SchnittSpurStand {
                                spur,
                                wert: w.ist,
                                soll: w.soll,
                                schreiber: w.schreiber.wort(),
                            },
                        )))
                    } else {
                        None
                    }
                })
                .unwrap_or_else(|| {
                    s.auftrag
                        .as_ref()
                        .map(|a| spuren_im_bericht(a, frame, s.je_takt))
                        .unwrap_or_default()
                })
        };
        Some(SchnittStatus {
            annahme: s.annahme,
            befehl_nummer,
            pcm_epoche,
            laeuft: stand.laeuft.load(Ordering::Relaxed),
            frame,
            takt: s.takt_an_frame(frame, handle.abtastrate)?,
            frames: s.frames,
            unterlauf: stand.unterlauf.load(Ordering::Relaxed),
            // `u32::MAX` heisst „noch nie nachgesehen" — dann steht dort `null` und kein
            // Strich für etwas, das es nicht gibt.
            vorrat_min: match stand.vorrat_min.load(Ordering::Relaxed) {
                u32::MAX => None,
                v => Some(v),
            },
            epoche: stand.epoche.load(Ordering::Relaxed),
            // Frames sind der Callbackzustand; Rückweg über dieselbe angenommene Uhr.
            schleife: match s.schleife {
                Some((von, bis)) => Some(crate::server::protocol::SchnittSchleife {
                    von: s.takt_an_frame(von, handle.abtastrate)?,
                    bis: s.takt_an_frame(bis, handle.abtastrate)?,
                }),
                None => None,
            },
            spuren,
            kette: Some(kette),
        })
    }

    /// Wieviele Kanäle gerade laufen.
    ///
    /// Ein Atomic, weil der Statusbericht ihn zehnmal je Sekunde liest und der
    /// Befehlsweg ihn selten schreibt.
    pub fn aktive_kanaele(&self) -> usize {
        usize::from(self.mischung().aktive_kanaele).clamp(1, MAX_KANAELE)
    }

    /// Das Belegungsschloss dieses Decks.
    ///
    /// Schlossfolge bei einem Weg mit Audio-Griff: F -> A -> B (Spiegelfolge, Audio-Lesegriff, Belegung), auch für
    /// Laden und Decktempo. Deren vorbereitende Prüfungen nehmen unter F selbst kurz A und laufen vor dem
    /// endgültigen Griff, nie unter einem zweiten A; der Ladeweg (`lade_track_intern`) nimmt A einmal vor B und
    /// reicht ihn an `validate_target` weiter. Reine Generationsanmeldungen brauchen nur B; A->B-Blattwege dürfen
    /// F weglassen, solange sie F nicht danach anfordern.
    pub fn deck_belegung(&self, deck: DeckId) -> std::sync::MutexGuard<'_, ()> {
        self.deck_belegung[deck.index()]
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Meldet eine neue Absicht für dieses Deck an und gibt ihre Zahl zurück.
    ///
    /// Zu rufen, wenn ein Ladevorgang beginnt — und zwar in der Befehlsschleife, vor
    /// dem `spawn`, nicht im Ladevorgang selbst. Sonst entschiede die Laune des
    /// Schedulers über die Reihenfolge: Ein `unloadTrack`, das unmittelbar
    /// hinterherkommt, zählte in der Befehlsschleife sofort hoch, und der noch nicht
    /// angelaufene Ladevorgang zöge sich danach eine neuere Zahl.
    pub fn neue_deck_generation(&self, deck: DeckId) -> u64 {
        self.deck_generation[deck.index()].fetch_add(1, Ordering::SeqCst) + 1
    }

    /// Welche Absicht für dieses Deck gerade gilt.
    pub fn deck_generation(&self, deck: DeckId) -> u64 {
        self.deck_generation[deck.index()].load(Ordering::SeqCst)
    }

    /// Meldet eine neue, möglicherweise länger vorbereitete Schnittfläche an.
    /// Die Zahl wird unter demselben Schloss geändert, unter dem der fertige
    /// Plan eingesetzt wird; damit kann ein älterer Abschluss die neuere
    /// Nutzerabsicht nicht in einem kleinen Prüf-/Schreibfenster überholen.
    pub fn neue_schnitt_generation(&self) -> u64 {
        let mut schnitt = self
            .schnitt
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        schnitt.ladegeneration = schnitt.ladegeneration.wrapping_add(1).max(1);
        schnitt.ladegeneration
    }

    /// Zurzeit gültige Schnittflächen-Absicht für kooperativen Abbruch auf
    /// Steuer- und Brokerpfaden. Der Audiocallback ruft dies nicht auf.
    pub fn schnitt_generation(&self) -> u64 {
        self.schnitt
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .ladegeneration
    }

    /// Vergisst alles, was zu dem Track in diesem Deck gehört.
    ///
    /// Alles steht hier zusammen statt zweimal nebeneinander: Der Befehl `unloadTrack`
    /// und das Abschalten eines Kanals müssen dasselbe tun, sonst hält die Engine ~400
    /// KiB Wellenform je Deck fest und die Oberfläche bekommt beim nächsten Abruf die
    /// Kurve eines längst entfernten Tracks.
    pub fn vergiss_track(&self, deck: DeckId) {
        // Unter dem Belegungsschloss, damit ein Ladevorgang nicht mitten
        // hinein seinen Track anlegen kann.
        let _belegung = self.deck_belegung(deck);
        let generation = self.deck_generation[deck.index()].fetch_add(1, Ordering::SeqCst) + 1;
        // Eine reine Entladeabsicht erzeugt keinen Folgeauftrag, muss den
        // bisherigen Brokerverbraucher aber sofort abmelden. Andere Decks,
        // die denselben Produzenten teilen, laufen dabei weiter.
        let _ = self
            .ressourcen
            .absicht_verwerfen(crate::ressourcen::Absicht {
                bereich: format!("deck:{}:laden", deck.kurz()),
                generation: generation.saturating_mul(8).saturating_add(7).max(1),
            });
        self.loesche_wellenform(deck);
        // Hotcues gehören zum Track, nicht zum Deck. Sie sind in der
        // Bibliothek gemerkt und kommen mit dem Track zurück.
        self.loesche_hotcues(deck);
        self.setze_deck_pfad(deck, None);
        self.setze_track_info(deck, None);
        self.setze_beatgrid(deck, None);
        self.setze_loop_basis(deck, None);
        // Auch den gemerkten Zeiger loswerden: Sonst holte ein
        // Gerätewechsel den eben entladenen Track zurück.
        self.setze_deck_track(deck, None);
        self.setze_deck_stream(deck, None);
        // Sync beschreibt die Beziehung des gerade geladenen Tracks. Bleibt sie beim
        // Entladen stehen, kann ein danach ausgeblendeter Kanal als unsichtbarer Master
        // alle sichtbaren Decks sperren.
        if self.sync_master() == Some(deck) {
            self.setze_sync_master(None);
        }
        self.setze_sync_dauer(deck, false);
        self.am_stueck.setze(deck, false);
        self.beende_korrektur(deck);
    }

    pub fn audio(&self) -> std::sync::RwLockReadGuard<'_, Option<AudioHandle>> {
        self.audio
            .read()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Hält die Reihenfolge von Audio-Befehlen und ihrem Steuerpfad-Spiegel.
    ///
    /// Der explizite Griff wird beim Track- und Gerätewechsel gebraucht: Dort
    /// reicht die Folge über mehrere bereits bestehende Schritte und der alte
    /// `AudioHandle` muss anschließend außerhalb des Schlosses fallen.
    pub(crate) fn audio_spiegel_sperre(&self) -> std::sync::MutexGuard<'_, ()> {
        self.audio_spiegel_folge
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Führt eine Audio-Senden-und-Spiegeln-Folge unteilbar gegenüber anderen
    /// Steuerverbindungen aus.
    ///
    /// Die Closure darf Steuerpfad-Arbeit verrichten; der Echtzeit-Callback
    /// ruft diese Methode nie auf.
    pub(crate) fn in_audio_spiegel_folge<T>(&self, f: impl FnOnce() -> T) -> T {
        let _folge = self.audio_spiegel_sperre();
        f()
    }

    /// Ob die Audio-Ausgabe läuft.
    pub fn hat_audio(&self) -> bool {
        self.audio().is_some()
    }

    /// Veröffentlicht den neuen Griff zusammen mit einer neuen Schnittgeneration.
    /// Die alte gesamte Schnittsteuerung gehört zum alten Gerät, auch bei gleicher Rate.
    /// Beide alten Zustände fallen beim Aufrufer außerhalb aller Schlösser.
    #[must_use = "alter Audio- und Schnittzustand müssen außerhalb der Schlösser fallen"]
    pub fn tausche_audio(&self, neu: AudioHandle) -> (Option<AudioHandle>, SchnittSteuerung) {
        let (alt, schnitt_alt) = {
            let mut halter = self
                .audio
                .write()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            // Dieselbe Schlossfolge wie ein fertiger Plan: Audio, dann Schnitt.
            // Vor der Veröffentlichung ist jeder alte Abschluss bereits ungültig.
            let mut schnitt = self
                .schnitt
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            let schnitt_alt = std::mem::take(&mut *schnitt);
            schnitt.ladegeneration = schnitt_alt.ladegeneration.wrapping_add(1).max(1);
            // Vor der Veröffentlichung des Griffs.
            self.seq_stream_epoche
                .store(stream_epoche_von(Some(&neu)), Ordering::Release);
            let alt = halter.replace(neu);
            drop(schnitt);
            drop(halter);
            (alt, schnitt_alt)
        };
        // Der alte Planungsdienst ist mit seinem Griff gegangen; keine Zeitlinie wird von selbst neu aktiviert.
        self.seq_zeitlinien_nach_streamwechsel();
        // Das Verbinden liest den Audio-Griff selbst; die Schreibschlösser sind frei.
        self.mithoeren_neu_verbinden();
        (alt, schnitt_alt)
    }

    /// Ein neuer Stream trägt keine Zeitlinie: Jeder Stand, an dem noch eine hing, wird zu „aus“ — und geht als
    /// solcher an alle Sitzungen, auch an die, die sie gestartet hat.
    ///
    /// Geräumt wird, was am ersetzten Stream hing — nicht, was am neuen schon bestätigt ist. Der neue Griff ist
    /// veröffentlicht, bevor diese Funktion läuft ([`Self::tausche_audio`] löst erst seine Schreibschlösser).
    fn seq_zeitlinien_nach_streamwechsel(&self) {
        #[cfg(test)]
        if crate::ressourcen::mutanten::aktiv("zeitlinie_ueberlebt_stream") {
            return;
        }
        let neuer_stand: Option<crate::server::protocol::EreignisStatus> = self
            .audio()
            .as_ref()
            .and_then(|a| a.ereignisstand())
            .map(Into::into);
        // Die Streamepoche des Dienstes, der jetzt läuft; `0` ohne Dienst — dann hängt jede aktive Zeitlinie.
        let laufend = neuer_stand.as_ref().map_or(0, |stand| stand.stream_epoche);
        #[cfg(test)]
        let laufend = if crate::ressourcen::mutanten::aktiv("raeumt_auch_neuen_stream") {
            0
        } else {
            laufend
        };
        self.seq_zeitlinien.send_if_modified(|eintraege| {
            let mut geaendert = false;
            for eintrag in eintraege.iter_mut().flatten() {
                if laufend != 0
                    && matches!(
                        &*eintrag,
                        Event::SeqZeitlinie { aktiv: true, stream_epoche, .. } if *stream_epoche == laufend
                    )
                {
                    continue;
                }
                if !zeitlinie_ausschalten(eintrag, neuer_stand.as_ref()) {
                    continue;
                }
                if let Event::SeqZeitlinie {
                    id,
                    session_id,
                    transport_revision,
                    ..
                } = eintrag
                {
                    *id = 0;
                    *session_id = Some(SITZUNG_ENGINE);
                    *transport_revision = transport_revision.saturating_add(1);
                }
                geaendert = true;
            }
            geaendert
        });
    }

    /// Eine Absage hinter der Installation räumt den Stand: Das Klangladen hat den Planungsdienst die Zeitlinie
    /// `verworfene_epoche` installieren lassen. Der Stand, der noch von der ersetzten Zeitlinie spricht, wird zu
    /// „aus“ und geht als solcher an alle Sitzungen, mit dem Ursprung [`SITZUNG_ENGINE`] wie nach einem
    /// Streamwechsel. Das Projekt bleibt gebunden.
    pub(super) fn seq_zeitlinie_nach_absage(
        &self,
        adresse: u8,
        stream: u64,
        verworfene_epoche: u32,
        neuer_stand: Option<crate::server::protocol::EreignisStatus>,
    ) {
        let index = match adresse {
            255 => 0,
            a if usize::from(a) < MAX_KANAELE => usize::from(a) + 1,
            _ => return,
        };
        self.seq_zeitlinien.send_if_modified(|eintraege| {
            let Some(eintrag) = eintraege[index].as_mut() else {
                return false;
            };
            let ersetzt = matches!(
                &*eintrag,
                Event::SeqZeitlinie { aktiv: true, stream_epoche, zeitlinien_epoche, .. }
                    if *stream_epoche == stream
                        && zeitlinien_epoche.is_none_or(|epoche| epoche < verworfene_epoche)
            );
            if !ersetzt || !zeitlinie_ausschalten(eintrag, neuer_stand.as_ref()) {
                return false;
            }
            if let Event::SeqZeitlinie {
                id,
                session_id,
                transport_revision,
                ..
            } = eintrag
            {
                *id = 0;
                *session_id = Some(SITZUNG_ENGINE);
                *transport_revision = transport_revision.saturating_add(1);
            }
            true
        });
    }

    /// Das Mithören gehört zum neuen Strom: Der Monitor-Ring des Mikrofons wandert genau einmal je Eingangsstrom zum
    /// Callback (`setze_mithoeren`, `Mithoerwunsch::ring_uebergeben`). Ein neuer Audio-Griff hat einen neuen Callback und ein
    /// neues Mikrofon, ein getauschtes Mikrofon einen neuen Ring.
    ///
    /// Gelingt das Verbinden nicht (kein Mikrofon mehr, eine andere Rate), steht der Wunsch auf aus — der Spiegel sagt
    /// nicht „an“, wo nichts klingt (ein Satz im Protokoll).
    fn mithoeren_neu_verbinden(&self) {
        #[cfg(test)]
        if self.mithoeren_ohne_neuverbinden.load(Ordering::Relaxed) {
            return;
        }
        let wunsch = {
            let mut m = self
                .mischung
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            let w = &mut m.mithoeren;
            w.ring_uebergeben = false;
            *w
        };
        if !(wunsch.anlage || wunsch.kopfhoerer) {
            return;
        }
        if let Err(grund) = self.setze_mithoeren(wunsch.anlage, wunsch.kopfhoerer) {
            let mut m = self
                .mischung
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            let w = &mut m.mithoeren;
            w.anlage = false;
            w.kopfhoerer = false;
            self.merke_mischungswechsel();
            tracing::warn!(
                grund = %grund,
                "Das Mithören ließ sich im neuen Strom nicht verbinden — es steht auf aus"
            );
        }
    }

    #[cfg(test)]
    pub(crate) fn mithoeren_ohne_neuverbinden_setzen(&self, an: bool) {
        self.mithoeren_ohne_neuverbinden
            .store(an, Ordering::Relaxed);
    }

    // ── Automatischer Neuaufbau
    //
    // Fünf schmale Zugänge statt eines `pub`-Feldes: Der Zustandsautomat
    // liegt in `neuaufbau.rs`, und wer ihn von aussen anfassen kann, kann
    // ihn auch von aussen in eine Lage bringen, die seine Tests nicht
    // kennen. Ein vergifteter Mutex wird übernommen statt zu panicken —
    // ein Ausfall ist der schlechteste Zeitpunkt für einen zweiten.

    /// Ein Ausfall beginnt (oder ein laufender bekommt einen neuen Grund).
    pub(crate) fn neuaufbau_verloren(&self, grund: &'static str) {
        self.neuaufbau
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .verloren(grund);
    }

    /// Ein Versuch ist gescheitert.
    pub(crate) fn neuaufbau_gescheitert(&self) {
        self.neuaufbau
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .gescheitert();
    }

    pub(crate) fn neuaufbau_steht_auf(&self, geraet: &str, wunsch_fehlt: Option<String>) {
        self.neuaufbau
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .steht_auf(geraet, wunsch_fehlt);
    }

    /// Spielt an irgendeiner Adresse eine Zeitlinie? Ein Gerätewechsel risse sie ab.
    pub(crate) fn zeitlinie_spielt(&self) -> bool {
        self.seq_zeitlinien
            .borrow()
            .iter()
            .flatten()
            .any(|e| matches!(e, Event::SeqZeitlinie { spielend: true, .. }))
    }

    /// Ob gerade ein Neuaufbau ansteht oder läuft — und warum.
    ///
    /// Zwei Quellen, weil eine ein Loch liesse. Der Wächter sieht den Grund erst
    /// bei seinem nächsten Takt, also bis zu 250 ms nachdem der Fehler-Callback ihn
    /// abgelegt hat.
    pub(crate) fn neuaufbau_unterwegs(
        &self,
        telemetrie: &crate::audio::Telemetrie,
    ) -> Option<String> {
        let lage = self
            .neuaufbau
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .bericht();
        if lage.laeuft {
            return Some(
                lage.letzter_grund
                    .unwrap_or_else(|| "Grund unbekannt".to_string()),
            );
        }
        let grund = telemetrie
            .neuaufbau_grund
            .load(std::sync::atomic::Ordering::Relaxed);
        (grund != crate::audio::neuaufbaugrund::KEINER)
            .then(|| crate::audio::neuaufbaugrund::klartext(grund).to_string())
    }

    /// Der Bericht für die Oberfläche.
    pub(crate) fn neuaufbau_bericht(&self) -> crate::server::protocol::NeuaufbauStatus {
        self.neuaufbau
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .bericht()
    }

    /// Merkt sich den dekodierten Track eines Decks, oder vergisst ihn.
    ///
    /// Nur der Zeiger — `GeteilterTrack` ist ein `Arc`. Der Gerätewechsel
    /// schickt ihn dem neuen Callback erneut, statt die Datei noch einmal zu
    /// dekodieren.
    pub fn setze_deck_track(&self, deck: DeckId, track: Option<crate::decode::GeteilterTrack>) {
        let mut halter = self
            .deck_tracks
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = track;
        drop(halter);
        self.vergiss_deck_laeuft_ziel(deck);
    }

    /// Der gemerkte Track eines Decks.
    pub fn deck_track(&self, deck: DeckId) -> Option<crate::decode::GeteilterTrack> {
        let halter = self
            .deck_tracks
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()].clone()
    }

    /// Setzt oder entfernt den Steuerpfadgriff einer gestreamten Deckquelle.
    pub(super) fn setze_deck_stream(
        &self,
        deck: DeckId,
        stream: Option<super::deck_stream::DeckStreamGriff>,
    ) {
        let mut halter = self
            .deck_streams
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let alt = std::mem::replace(&mut halter[deck.index()], stream);
        drop(halter);
        self.vergiss_deck_laeuft_ziel(deck);
        // Die Pumpe des abgelösten Griffs schläft im Takt oder wartet auf einen
        // Block. Ein Weckruf lässt sie ihre Ablösung sofort sehen und ihre
        // Anfrage fallen — statt Brokerarbeit für eine Quelle zu halten, die
        // niemand mehr hört.
        if let Some(alt) = alt {
            alt.wecken();
        }
    }

    /// Die geteilten Wartezähler dieses Decks — derselbe Verweis über alle Quellen und
    /// Neuaufbauten hinweg.
    pub(super) fn stream_zaehler(
        &self,
        deck: DeckId,
    ) -> Arc<crate::ressourcen::pcm_stream::StreamZaehler> {
        Arc::clone(&self.deck_zaehler[deck.index()])
    }

    /// `taktReset`: Die längste Lücke jedes Decks beginnt von vorn. Die
    /// Lebensdauerzähler daneben bleiben, wie sie sind.
    pub(super) fn stream_maxima_zuruecksetzen(&self) {
        for zaehler in &self.deck_zaehler {
            zaehler.laengste_luecke.store(0, Ordering::Relaxed);
        }
    }

    /// Meldet dem Vorhalt eines Decks einen Transportbefehl, bevor der Callback ihn
    /// ausführt: Die Pumpe plant ihren Cursor aus dem Ziel statt aus der Telemetrie,
    /// die dem Befehl um eine Callback-Periode nachläuft, und wird sofort geweckt.
    /// `position` und `am_ende` sind die letzten Telemetriewerte des Decks.
    pub(super) fn deck_transport(
        &self,
        deck: DeckId,
        transport: super::deck_stream::Transport,
        position: u64,
        am_ende: bool,
    ) {
        if let Some(griff) = self.deck_stream(deck) {
            griff.transport(transport, position, am_ende);
        }
    }

    /// Was ein Deck über sein Warten auf PCM sagt, für den Statusbericht. Ohne
    /// Streamquelle im Deck ein leerer Bericht.
    fn stream_bericht(
        &self,
        deck: DeckId,
        position: u64,
        schleife: Option<(u64, u64)>,
        abtastrate: u32,
    ) -> StreamBericht {
        let Some(griff) = self.deck_stream(deck) else {
            return StreamBericht::default();
        };
        let z = &self.deck_zaehler[deck.index()];
        // Erst die Zahl (Acquire), dann der Wert: Wer die neue Zahl sieht, sieht
        // auch ihre Wartezeit (der Callback schreibt in umgekehrter Reihenfolge).
        let anzahl = z.bereit_anzahl.load(Ordering::Acquire);
        let frames = z.bereit_frames.load(Ordering::Relaxed);
        // Wer die neue Zahl mit `Acquire` sieht, sieht auch das `wartet = false` davor — aber nur,
        // wenn `wartet` danach gelesen wird. In einem Struct-Literal hängt diese Ordnung an der
        // Schreibweise der Felder; zwei `let` machen sie zu einem Satz, den ein Umsortieren der
        // Felder nicht trifft.
        let abbrueche = z.abbrueche.load(Ordering::Acquire);
        let wartet = z.wartet.load(Ordering::Relaxed);
        StreamBericht {
            lade_generation: Some(griff.generation),
            stream_fehlframes_gesamt: z.fehlframes.load(Ordering::Relaxed),
            stream_luecken_anzahl: z.luecken.load(Ordering::Relaxed),
            stream_abbrueche: abbrueche,
            stream_laengste_luecke_frames: z.laengste_luecke.load(Ordering::Relaxed),
            pcm_vorrat_frames: Some(griff.vorrat(position, schleife)),
            bereit_nach_ms: (anzahl > 0 && abtastrate > 0).then(|| {
                // Eine Nachkommastelle: 480 Frames sind 10,0 ms, nicht „10".
                (f64::from(frames) * 10_000.0 / f64::from(abtastrate)).round() / 10.0
            }),
            bereit_anzahl: anzahl,
            wartet_auf_quelle: wartet,
            stream_aufgegeben: griff.aufgabe(),
        }
    }

    /// Klont nur den kleinen Steuerpfadgriff, keine PCM-Daten.
    pub(super) fn deck_stream(&self, deck: DeckId) -> Option<super::deck_stream::DeckStreamGriff> {
        self.deck_streams
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]
        .clone()
    }

    /// Identitaetspruefung fuer die asynchrone Pumpe. Die Generation allein
    /// reicht nicht, falls ein Test oder Wiederaufbau denselben Wert erneut
    /// einsetzt.
    pub(super) fn ist_deck_stream(
        &self,
        deck: DeckId,
        stream: &super::deck_stream::DeckStreamGriff,
    ) -> bool {
        self.deck_stream(deck)
            .is_some_and(|aktuell| Arc::ptr_eq(&aktuell, stream))
    }

    /// Fordert das Herunterfahren an — der dritte Weg neben Fenster und Strg+C.
    ///
    /// Kehrt sofort zurück. Das eigentliche Herunterfahren erledigt `schlusssignal()`
    /// in `main.rs`, damit die Antwort auf den Befehl noch über die Leitung geht.
    pub fn beenden_anfordern(&self) {
        self.beenden.notify_one();
    }

    /// Wartet, bis jemand [`AppState::beenden_anfordern`] gerufen hat.
    ///
    /// Ohne Anforderung kehrt sie nie zurück — genau das prüft der Test unten
    /// gegen einen Timeout ab, sonst wäre der Auslöser ein Selbstläufer.
    pub async fn warte_auf_beenden(&self) {
        self.beenden.notified().await;
    }

    /// Legt die Wellenform eines Decks ab und gibt die URL zurück, unter der
    /// die Oberfläche sie abholen kann.
    ///
    /// Ein vergifteter Mutex kann hier nicht auftreten: unter dem Schloss wird
    /// nur zugewiesen, und Zuweisung kann nicht panicken. Falls doch, wird der
    /// innere Wert genommen, statt die ganze Engine mitzureißen.
    pub(super) fn setze_wellenform_gehalten(
        &self,
        deck: DeckId,
        track_generation: u64,
        wfm: Vec<u8>,
        quellenfassung: String,
    ) -> Option<String> {
        let mut halter = self.wellenformen.lock().unwrap_or_else(|v| v.into_inner());
        if self.deck_generation(deck) != track_generation {
            return None;
        }
        let stand = self
            .wellenform_stand
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        halter[deck.index()] = Some(Deckwelle {
            bytes: Arc::from(wfm.into_boxed_slice()),
            stand,
            track_generation,
            quellenfassung,
        });
        Some(format!("/wellenform/{}?v={stand}", deck.kurz()))
    }

    /// Nur alte Byte-/URL-Fixtures brauchen eine Welle ohne Quellenbeleg.
    #[cfg(test)]
    pub fn setze_wellenform(&self, deck: DeckId, wfm: Vec<u8>) -> String {
        self.setze_wellenform_gehalten(deck, self.deck_generation(deck), wfm, String::new())
            .expect("gleiche Testgeneration")
    }

    /// Nimmt die Wellenform eines Decks wieder herunter.
    pub fn loesche_wellenform(&self, deck: DeckId) {
        let mut halter = self
            .wellenformen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = None;
    }

    /// Startet die Aufnahme(n) für eine Quelle.
    ///
    /// `pfad` ist der Master-Pfad; die Mikrofonspur leitet sich daraus ab
    /// (`mein-set.wav` → `mein-set-mikro.wav`). Bei
    /// [`Aufnahmequelle::Beides`] entstehen zwei Dateien, keine
    /// gemischte.
    #[cfg(test)]
    pub fn starte_aufnahmen(
        &self,
        pfad: &std::path::Path,
        quelle: crate::server::protocol::Aufnahmequelle,
    ) -> Result<(), String> {
        self.starte_aufnahmen_mit_kennung(pfad, quelle).map(|_| ())
    }

    pub fn starte_aufnahmen_mit_kennung(
        &self,
        pfad: &std::path::Path,
        quelle: crate::server::protocol::Aufnahmequelle,
    ) -> Result<u64, String> {
        let _folge = self
            .aufnahme_folge
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *_folge {
            return Err("Die Engine wird beendet; keine neue Aufnahme startbar".into());
        }
        if quelle.mit_rechner() {
            if self.aufnahme_status().is_some() {
                return Err("Es läuft bereits eine Aufnahme".to_string());
            }
            pruefe_beide_frei(pfad, quelle)?;
            let kennung = self.naechste_aufnahmekennung()?;
            let neu = super::rechneraufnahme::Rechneraufnahme::starte(
                &crate::aufnahme::rechner_pfad(pfad),
            )?;
            *self.rechner() = Some(neu);
            return Ok(kennung);
        }
        let griff = self.audio();
        let audio = griff
            .as_ref()
            .ok_or_else(|| "Audio-Ausgabe läuft nicht".to_string())?;
        let mikro_pfad = crate::aufnahme::mikro_pfad(pfad);

        // Eine vorhandene Aufnahme wird nicht überschrieben. `File::create` kürzte die
        // Datei wortlos auf null.
        pruefe_beide_frei(pfad, quelle)?;

        let mut master_halter = self
            .aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let mut mikro_halter = self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        if master_halter.is_some() || mikro_halter.is_some() || self.rechner().is_some() {
            return Err("Es läuft bereits eine Aufnahme".to_string());
        }

        // Der Griff wird erst danach getauscht. Ein `recStart`, das in dieses Fenster
        // fällt, bekommt den alten Griff und legt seine Aufnahme an einen Ring, den
        // der tote Callback nie wieder füllt: eine WAV mit gültigem Kopf und null Frames,
        // ohne ein Wort dazu.
        if let Some(grund) = self.neuaufbau_unterwegs(audio.telemetrie()) {
            return Err(format!(
                "Der Ausgabestrom wird gerade neu aufgebaut ({grund}). \
                 Eine Aufnahme jetzt bekäme keine Frames — kurz warten \
                 und noch einmal starten."
            ));
        }

        // ── Zuerst das Mikrofon ──────────────────────────────────────
        let kennung = self.naechste_aufnahmekennung()?;
        // Die wackligere der beiden Quellen zuerst.
        if quelle.mit_mikrofon() {
            let mut mikro = audio.mikro();
            if !mikro.ist_aktiv() {
                return Err(mikro.fehler.clone().unwrap_or_else(|| {
                    "Es ist kein Mikrofon gewählt. Erst im Technik-Panel eines auswählen."
                        .to_string()
                }));
            }
            let an = Arc::clone(&mikro.datei_an);
            let grenze = Arc::clone(&mikro.datei_grenze);
            let (empfaenger, sender) =
                hole_lesegriff(&mut mikro.datei_puffer, &self.mikro_rueckgabe, &an, &grenze)
                    .ok_or_else(|| {
                        "Mikrofonpuffer nicht verfügbar oder alter Aufnahmeabgriff noch aktiv"
                            .to_string()
                    })?;
            mikro.stand.verworfen.store(0, Ordering::Relaxed);
            let neu = crate::aufnahme::Aufnahme::starte(
                &mikro_pfad,
                // Die Rate und die Kanalzahl des Eingangs, nicht die der
                // Ausgabe: Der `WavSchreiber` trägt beide im Kopf, und Mono
                // bleibt Mono — das aufzublasen verdoppelte die Grösse und
                // trüge keine Information.
                mikro.rate,
                mikro.kanaele,
                empfaenger,
                sender,
            )
            .map_err(|e| format!("Mikrofonaufnahme nicht startbar: {e}"))?;
            mikro.datei_an.store(true, Ordering::SeqCst);
            *mikro_halter = Some(neu);
        }

        // ── Dann der Master ──────────────────────────────────────────
        if quelle.mit_master() {
            let mut puffer = audio
                .aufnahme_puffer
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            let griffe = hole_lesegriff(
                &mut puffer,
                &self.aufnahme_rueckgabe,
                &audio.aufnahme_an,
                &audio.aufnahme_grenze,
            );
            drop(puffer);
            let Some((empfaenger, sender)) = griffe else {
                // Der Master kommt nicht — dann darf auch das Mikrofon nicht
                // allein weiterlaufen: Wer „beides" bestellt hat, bekommt
                // beides oder nichts.
                drop(master_halter);
                drop(mikro_halter);
                if let Err(e) = self.raeume_ab(audio) {
                    return Err(format!("Aufnahmepuffer nicht verfügbar; {e}"));
                }
                return Err("Aufnahmepuffer nicht verfügbar".to_string());
            };

            audio.aufnahme_verworfen.store(0, Ordering::Relaxed);
            let neu = crate::aufnahme::Aufnahme::starte(
                pfad,
                audio.abtastrate,
                // Nicht `audio.kanaele`: Liegt ein zweiter Ausgang auf einem eigenen Kanalpaar
                // desselben Streams (Cue auf 3/4, Booth auf 5/6), ist der Gerätepuffer vier- oder
                // sechskanalig, die Aufnahme aber zweikanalig — Kopfhörer- und Monitorweg gehören
                // nicht in die Aufnahme.
                audio.aufnahme_kanaele,
                empfaenger,
                sender,
            );
            let neu = match neu {
                Ok(a) => a,
                Err(e) => {
                    drop(master_halter);
                    drop(mikro_halter);
                    if let Err(rueckzug) = self.raeume_ab(audio) {
                        return Err(format!("Aufnahme nicht startbar: {e}; {rueckzug}"));
                    }
                    return Err(format!("Aufnahme nicht startbar: {e}"));
                }
            };

            if let Err(e) = audio.aufnahme_grenze.beginne_herkunft(&audio.aufnahme_an) {
                let ende = neu.beende();
                drop(master_halter);
                drop(mikro_halter);
                let rueckzug = self.raeume_ab(audio);
                return Err(format!(
                    "{e}; Writerabschluss: {ende:?}; Rückzug: {rueckzug:?}"
                ));
            }

            // Erst jetzt den Abgriff im Callback einschalten — sonst liefe der
            // Puffer voll, bevor jemand ihn leert.
            audio.aufnahme_an.store(true, Ordering::SeqCst);
            *master_halter = Some(neu);
        }

        Ok(kennung)
    }

    fn naechste_aufnahmekennung(&self) -> Result<u64, String> {
        self.aufnahme_kennung
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
            .map(|n| n + 1)
            .map_err(|_| "Aufnahmekennungen sind ausgeschöpft".to_string())
    }

    /// Hält eine schon gestartete Mikrofonaufnahme wieder an.
    ///
    /// Nur für den Rückzug in [`AppState::starte_aufnahmen`]: Wenn der
    /// Master nicht kommt, darf das Mikrofon nicht allein weiterlaufen.
    fn raeume_ab(&self, audio: &AudioHandle) -> Result<(), String> {
        // Der aufrufende Start haelt nur noch die Lifecyclefolge. Status-
        // und Mikromutexe bleiben auch beim Rueckzug frei.
        if self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
        {
            return Ok(());
        }
        let (an, grenze) = {
            let mikro = audio.mikro();
            (Arc::clone(&mikro.datei_an), Arc::clone(&mikro.datei_grenze))
        };
        grenze.schalte_ab(&an);
        if !grenze.warte_auf_ruhe(std::time::Instant::now() + std::time::Duration::from_secs(1)) {
            return Err("Mikrofon-Rueckzug wartet noch auf den echten Aufnahmeabgriff; Aufnahme bleibt zum erneuten Stop gebunden".into());
        }
        if let Some(a) = nimm_heraus(&self.mikro_aufnahme) {
            a.beende().map_err(|e| format!("Mikrofon-Rueckzug: {e}"))?;
        }
        Ok(())
    }

    /// Beendet alle laufenden Aufnahmen und gibt ihre Dateipfade zurück.
    ///
    /// Ein Befehl für beide: Wer zwei Dateien gestartet hat, schliesst sie mit einem
    /// `recStop`. Zwei Befehle wären zwei Gelegenheiten, eine der beiden offen zu
    /// lassen — und eine WAV mit falscher Länge im Kopf ist unbrauchbar.
    pub fn beende_aufnahmen(&self) -> Result<Vec<String>, String> {
        self.beende_aufnahmen_mit_kennung(None).map(|(_, p)| p)
    }

    /// Vergleich unter derselben Lifecyclefolge wie der tatsächliche Writerabschluss.
    pub fn beende_aufnahmen_mit_kennung(
        &self,
        erwartet: Option<u64>,
    ) -> Result<(u64, Vec<String>), String> {
        self.beende_aufnahmen_mit_pruefung(erwartet)
            .map(|(id, pfade, _)| (id, pfade))
    }

    pub fn beende_aufnahmen_mit_pruefung(
        &self,
        erwartet: Option<u64>,
    ) -> Result<(u64, Vec<String>, Vec<crate::aufnahme::Pruefauftrag>), String> {
        let _folge = self
            .aufnahme_folge
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let kennung = self.aufnahme_kennung.load(Ordering::Acquire);
        if erwartet.is_some_and(|id| id != kennung) {
            return Err(
                "Die bestellte Aufnahme ist nicht mehr die laufende; kein fremder Take beendet"
                    .into(),
            );
        }
        self.beende_aufnahmen_in_folge()
            .map(|(p, pruefungen)| (kennung, p, pruefungen))
    }

    /// Derselbe Abschluss vor WS-Beenden, Fensterende und Strg+C.
    /// Erst nach beiden echten Writerjoins neue Aufnahmen dauerhaft sperren.
    /// Ein Fehler behaelt die laufende Engine/Recorder; kein Shutdownsignal.
    pub fn bereite_beenden_vor(&self) -> Result<Vec<String>, String> {
        self.bibliothek_zu_ende();
        let mut folge = self
            .aufnahme_folge
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let mut pfade = if self.aufnahme_am_ausgang() {
            self.beende_aufnahmen_in_folge()?.0
        } else {
            Vec::new()
        };
        // Zu ist sie danach in jedem Fall. War nichts zu hören, hält das niemanden vom Beenden ab.
        if let Some(rechner) = nimm_heraus(&self.rechner_aufnahme) {
            match rechner.beende() {
                Ok((pfad, _)) => pfade.push(pfad),
                Err(grund) => {
                    tracing::info!(grund, "Aufnahme vom Rechner vor dem Beenden geschlossen");
                }
            }
        }
        // Ein neuer recStart aus einer anderen Verbindung darf hier nicht
        // hineinschluepfen.
        *folge = true;
        Ok(pfade)
    }

    fn beende_aufnahmen_in_folge(
        &self,
    ) -> Result<(Vec<String>, Vec<crate::aufnahme::Pruefauftrag>), String> {
        if let Some(rechner) = nimm_heraus(&self.rechner_aufnahme) {
            let (pfad, auftrag) = rechner.beende()?;
            return Ok((vec![pfad], vec![auftrag]));
        }
        let griff = self.audio();
        let audio = griff
            .as_ref()
            .ok_or_else(|| "Audio-Ausgabe läuft nicht".to_string())?;
        let master_da = self
            .aufnahme
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        let mikro_da = self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_some();
        if !master_da && !mikro_da {
            return Err("Es läuft keine Aufnahme".to_string());
        }
        let mikro_abgriff = if mikro_da {
            let mikro = audio.mikro();
            Some((Arc::clone(&mikro.datei_an), Arc::clone(&mikro.datei_grenze)))
        } else {
            None
        };
        // Erst beide Abgriffe abschalten. Die Producerwachen sind geliehen;
        // ihre echten Austritte liegen hinter allen Ringwrites des Blocks.
        if master_da {
            audio.aufnahme_grenze.schalte_ab(&audio.aufnahme_an);
        }
        if let Some((an, grenze)) = &mikro_abgriff {
            grenze.schalte_ab(an);
        }
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(1);
        if (master_da && !audio.aufnahme_grenze.warte_auf_ruhe(deadline))
            || mikro_abgriff
                .as_ref()
                .is_some_and(|(_, g)| !g.warte_auf_ruhe(deadline))
        {
            // Noch nicht herausnehmen/Drop/Join: derselbe Recorder bleibt
            // erhalten. Statusmutex und Mikrofonmutex sind beim Warten frei.
            return Err("Aufnahmestopp wartet noch auf einen echten Abgriff; Datei bleibt zum erneuten Stop gebunden".into());
        }
        let mikro = nimm_heraus(&self.mikro_aufnahme);
        let master = nimm_heraus(&self.aufnahme);
        let mut pfade = Vec::new();
        if let Some(a) = &mikro {
            pfade.push(a.pfad().display().to_string());
        }
        if let Some(a) = &master {
            pfade.push(a.pfad().display().to_string());
        }

        // Beide Schlösser sind ab hier frei. Erst jetzt wird gewartet.
        let mut schaeden = Vec::new();
        let mut pruefungen = Vec::new();
        if let Some(a) = mikro {
            let (ende, auftrag) = a.beende_mit_pruefauftrag();
            pruefungen.push(auftrag);
            if let Err(e) = ende {
                schaeden.push(e);
            }
        }
        if let Some(a) = master {
            let status = Arc::clone(&a.status);
            let pfad = a.pfad().to_path_buf();
            let (ende, auftrag) = a.beende_mit_pruefauftrag();
            pruefungen.push(auftrag);
            if let Some(k) = audio.aufnahme_grenze.herkunft() {
                let bericht = k.beende(
                    &pfad,
                    status.frames.load(Ordering::Acquire),
                    status.schreiber_beendet.load(Ordering::Acquire),
                    ende.is_ok(),
                    audio.aufnahme_verworfen.load(Ordering::Acquire),
                );
                if let Err(e) = bericht.sichere(&pfad) {
                    schaeden.push(e);
                }
            }
            if let Err(e) = ende {
                schaeden.push(e);
            }
        }

        if pfade.is_empty() {
            return Err("Es läuft keine Aufnahme".to_string());
        }
        if !schaeden.is_empty() {
            return Err(format!("Aufnahme unvollständig — {}", schaeden.join(" · ")));
        }
        Ok((pfade, pruefungen))
    }

    /// Wirft jeden Lese-Griff weg, der noch im Rückkanal liegt.
    ///
    /// Der Rückkanal ist einer für die ganze Engine, die Ringbuffer sind es nicht:
    /// Jeder neu gebaute Stream bringt seinen eigenen mit. Nach einem Tausch liegt im
    /// Kanal also ein `Consumer`, dessen Ring niemand mehr füllt — und weil ein `mpsc`
    /// der Reihe nach herausgibt, bekäme ihn [`AppState::starte_aufnahme`] beim
    /// übernächsten Mal in die Hand.
    pub(crate) fn leere_aufnahme_rueckkanal(&self) -> usize {
        leere_rueckkanal(&self.aufnahme_rueckgabe) + leere_rueckkanal(&self.mikro_rueckgabe)
    }

    /// Dasselbe nur für das Mikrofon.
    ///
    /// Der Eingang wird eigenständig getauscht: `setze_mikrofon` baut allein
    /// den Eingangsstrom neu und lässt die Ausgabe in Ruhe. Damit stirbt der
    /// Mikrofonring ohne dass der Audio-Griff getauscht würde — und
    /// [`AppState::leere_aufnahme_rueckkanal`], das an genau diesem Tausch
    /// hängt, läuft dabei nie.
    pub(crate) fn leere_mikro_rueckkanal(&self) -> usize {
        leere_rueckkanal(&self.mikro_rueckgabe)
    }

    fn rechner(
        &self,
    ) -> std::sync::MutexGuard<'_, Option<super::rechneraufnahme::Rechneraufnahme>> {
        self.rechner_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Ob eine Aufnahme am Ausgabestrom hängt: Master oder Mikrofon. Fällt er, fällt sie mit. Was vom Rechner kommt, läuft weiter.
    pub(super) fn aufnahme_am_ausgang(&self) -> bool {
        let laeuft = |halter: &Mutex<Option<crate::aufnahme::Aufnahme>>| {
            halter.lock().unwrap_or_else(|e| e.into_inner()).is_some()
        };
        laeuft(&self.aufnahme) || laeuft(&self.mikro_aufnahme)
    }

    /// Wohin gerade aufgenommen wird — je laufende Aufnahme ein Eintrag.
    ///
    /// Für `recMark`: Jede Datei bekommt ihre eigene Marke mit ihrem eigenen
    /// Zeitstempel. Deshalb kommen Pfad, Frames und Rate zusammen zurück: Die Zeit wird
    /// aus den Frames dieser Aufnahme gerechnet, nicht aus der Wanduhr — Master und
    /// Mikrofon laufen mit möglicherweise verschiedenen Raten und haben verschiedene
    /// Aussetzer gesehen.
    pub fn laufende_aufnahmen(&self) -> Vec<(std::path::PathBuf, u64, u32)> {
        let mut liste = Vec::new();
        let griff = self.audio();
        let master_rate = griff.as_ref().map_or(0, |a| a.abtastrate);
        let mikro_rate = griff.as_ref().map_or(0, |a| a.mikro().rate);
        drop(griff);

        if let Some(a) = self
            .aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .as_ref()
        {
            liste.push((
                a.pfad().to_path_buf(),
                a.status.frames.load(Ordering::Relaxed),
                master_rate,
            ));
        }
        if let Some(a) = self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .as_ref()
        {
            liste.push((
                a.pfad().to_path_buf(),
                a.status.frames.load(Ordering::Relaxed),
                mikro_rate,
            ));
        }
        liste.extend(self.rechner().as_ref().map(|r| r.laufend()));
        liste
    }

    /// Zustand der Aufnahme für den Statusbericht.
    ///
    /// `Some` heisst: Es läuft mindestens eine Aufnahme — Master, Mikrofon oder
    /// beide. Frames, verworfene Samples und die Zahl der Dateien kommen aus der
    /// Master-Aufnahme, wenn eine läuft, sonst aus der Mikrofonaufnahme.
    pub fn aufnahme_status(&self) -> Option<(u64, u64, u64, u64)> {
        self.aufnahme_status_mit_handle(self.audio().as_ref())
    }

    /// Dasselbe mit dem Griff, den der Statusbericht schon hält. Ein zweites Lesen
    /// darunter stünde hinter jedem wartenden Gerätewechsel, und der hinter dem ersten
    /// ([`Self::beatlage_mit_handle`]): Eine Aufnahme vom Rechner hält ihn nicht auf,
    /// er kann also wirklich warten.
    fn aufnahme_status_mit_handle(
        &self,
        audio: Option<&AudioHandle>,
    ) -> Option<(u64, u64, u64, u64)> {
        let master = self
            .aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        if let Some(a) = master.as_ref() {
            let verworfen_callback =
                audio.map_or(0, |x| x.aufnahme_verworfen.load(Ordering::Relaxed));
            return Some((
                a.status.frames.load(Ordering::Relaxed),
                verworfen_callback,
                a.status.dateien.load(Ordering::Relaxed),
                self.aufnahme_kennung.load(Ordering::Acquire),
            ));
        }
        drop(master);

        let rechner = self.rechner().as_ref().map(|r| (r.laufend(), r.zaehler()));
        if let Some(((_, frames, rate), (verworfen, dateien))) = rechner {
            // In Frames des Ausgangs: Durch dessen Rate teilt, wer die Dauer anzeigt.
            let ausgang = audio.map_or(rate, |x| x.abtastrate);
            return Some((
                frames * u64::from(ausgang) / u64::from(rate),
                verworfen,
                dateien,
                self.aufnahme_kennung.load(Ordering::Acquire),
            ));
        }

        let mikro = self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let a = mikro.as_ref()?;
        let verworfen = audio.map_or(0, |x| x.mikro().stand.verworfen.load(Ordering::Relaxed));
        Some((
            a.status.frames.load(Ordering::Relaxed),
            verworfen,
            a.status.dateien.load(Ordering::Relaxed),
            self.aufnahme_kennung.load(Ordering::Acquire),
        ))
    }

    /// Woraus gerade aufgenommen wird, `None` wenn nichts läuft.
    ///
    /// Eine eigene Auskunft neben [`Self::aufnahme_status`]: Die zählt
    /// Frames, verworfene Samples und Teile einer Aufnahme (die
    /// `MAX_BYTES`-Teilung) und beantwortet damit „wie weit", nicht
    /// „woraus". Ohne diese Zeile wüsste eine Oberfläche nur, was sie
    /// selbst gestartet hat — nach einem Neuladen oder in einem zweiten
    /// Fenster stünde dort „Master", während zwei Dateien laufen.
    pub fn aufnahme_quelle(&self) -> Option<crate::server::protocol::Aufnahmequelle> {
        use crate::server::protocol::Aufnahmequelle;
        let master = self
            .aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .is_some();
        let mikro = self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .is_some();
        match (master, mikro) {
            (true, true) => Some(Aufnahmequelle::Beides),
            (true, false) => Some(Aufnahmequelle::Master),
            (false, true) => Some(Aufnahmequelle::Mikrofon),
            (false, false) => self.rechner().as_ref().map(|_| Aufnahmequelle::Rechner),
        }
    }

    /// Warum ein Schreib-Thread aufgehört hat, während seine Aufnahme noch im Zustand
    /// steht. `None` heisst: nichts passiert.
    ///
    /// Hier holt ihn der Statusbericht ab, zehnmal je Sekunde.
    pub fn aufnahme_fehler(&self) -> Option<String> {
        let master = self
            .aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .as_ref()
            .and_then(|a| a.status.fehler());
        let mikro = self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .as_ref()
            .and_then(|a| a.status.fehler());

        let mut schaeden = Vec::new();
        if let Some(g) = master {
            schaeden.push(format!("Master: {g}"));
        }
        if let Some(g) = mikro {
            schaeden.push(format!("Mikrofon: {g}"));
        }
        if let Some(g) = self.rechner().as_ref().and_then(|r| r.fehler()) {
            schaeden.push(format!("Rechner: {g}"));
        }
        if schaeden.is_empty() {
            return None;
        }
        // Ein ganzer Satz, weil die Oberfläche ihn unverändert hinschreibt
        // — und mit dem nächsten Schritt darin: Der Griff steht noch, und
        // nur `recStop` schliesst ihn.
        Some(format!(
            "Die Aufnahme schreibt nicht mehr mit — {}. Auf „Aufnahme beenden“ drücken; was bis dahin geschrieben wurde, bleibt erhalten.",
            schaeden.join(" · ")
        ))
    }

    /// Der Mikrofon-Eingang für den Statusbericht.
    ///
    /// Nimmt den Griff als Parameter statt ihn selbst zu holen: Der Aufrufer
    /// hält ihn ohnehin schon, und ein zweites Lesen desselben `RwLock` im
    /// selben Zug ist eine Gelegenheit zum Verklemmen, die niemand braucht.
    pub fn mikro_status(&self, audio: &AudioHandle) -> crate::server::protocol::MikroStatus {
        use crate::server::protocol::{MikroStatus, Pegel};
        let mikro = audio.mikro();
        let wunsch = self.mithoeren();
        MikroStatus {
            aktiv: mikro.ist_aktiv(),
            geraet: mikro.geraet.clone(),
            rate: mikro.rate,
            kanaele: mikro.kanaele,
            pegel: Pegel {
                spitze: mikro.stand.spitze(),
                rms: mikro.stand.rms(),
                gehalten: mikro.stand.gehalten(),
            },
            latenz_ms: mikro.latenz_ms(),
            periode_ms: mikro.periode_ms(),
            unterlauf: mikro.stand.unterlauf.load(Ordering::Relaxed),
            ueberlauf: mikro.stand.ueberlauf.load(Ordering::Relaxed),
            verworfen: mikro.stand.verworfen.load(Ordering::Relaxed),
            mithoeren_anlage: wunsch.anlage,
            mithoeren_kopfhoerer: wunsch.kopfhoerer,
            mithoeren_db: wunsch.db,
            // Der Grund steht im Bericht, nicht nur in der Absage: Wer die Oberflaeche neu
            // laedt, soll sehen, warum der Schalter nichts tut - und nicht erst durch einen
            // Klick daran erinnert werden.
            mithoeren_fehler: if mikro.ist_aktiv() && mikro.rate != audio.abtastrate {
                Some(format!(
                    "Der Eingang läuft mit {} Hz, die Ausgabe mit {} Hz — mithören geht nur bei gleicher Rate.",
                    mikro.rate, audio.abtastrate
                ))
            } else {
                None
            },
            fehler: mikro.fehler.clone(),
        }
    }

    /// Wählt das Mikrofon und baut nur den Eingangsstrom neu.
    ///
    /// Erst steht der neue, dann fällt der alte — dieselbe Reihenfolge wie
    /// beim Gerätewechsel. Die Ausgabe wird dabei nicht angefasst: Der
    /// Eingang hat seine eigene Uhr und seinen eigenen Thread, und an ihm
    /// hängt kein Ton, der abreissen könnte.
    pub fn setze_mikrofon(
        &self,
        wunsch: Option<&str>,
        endpunkt: Option<&str>,
    ) -> Result<(Option<String>, Option<String>), String> {
        self.setze_mikrofon_mit(|| match endpunkt {
            Some(_) => crate::audio::eingang::starte_mit_id(wunsch, endpunkt),
            None => crate::audio::eingang::starte(wunsch),
        })
    }

    /// Derselbe echte Treiberbau/Tausch unter der Aufnahme-Lifecyclefolge.
    /// Die Buildernaht laesst Tests den Bau anhalten, ohne einen Treiber zu erfinden.
    fn setze_mikrofon_mit(
        &self,
        bauen: impl FnOnce() -> crate::audio::eingang::Mikrofon,
    ) -> Result<(Option<String>, Option<String>), String> {
        let folge = self
            .aufnahme_folge
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        if *folge {
            return Err("Die Engine wird beendet; kein Mikrofonwechsel startbar".into());
        }
        if self
            .mikro_aufnahme
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .is_some()
        {
            return Err(
                "Während einer laufenden Mikrofonaufnahme lässt sich das Mikrofon nicht wechseln. Erst die Aufnahme beenden."
                    .to_string(),
            );
        }
        // Erst nachsehen, dann bauen, dann einhängen — und den Lesegriff dazwischen
        // nicht halten. `eingang::starte` wartet bis zu zehn Sekunden auf den Treiber; wer
        // den `RwLock` so lange liest, lässt einen gleichzeitigen Gerätewechsel genauso
        // lange auf sein Schreibschloss warten.
        if self.audio().is_none() {
            return Err("Audio-Ausgabe läuft nicht".to_string());
        }
        let neu = bauen();
        if let Some(grund) = neu.fehler.as_ref() {
            return Err(grund.clone());
        }
        let ergebnis = (neu.geraet.clone(), neu.geraet_id().map(str::to_string));

        let griff = self.audio();
        let Some(audio) = griff.as_ref() else {
            // In der Zwischenzeit ist die Ausgabe weggefallen. Der eben
            // gebaute Eingang wird hier fallengelassen — sein `Drop` beendet
            // seinen Thread, und niemand bleibt zurück.
            return Err("Audio-Ausgabe läuft nicht".to_string());
        };
        // Der alte fällt ausserhalb des Schlosses: Sein `Drop` beendet
        // den alten Eingangsthread, und das soll niemanden aufhalten, der
        // gerade den Status liest.
        let alt = audio.tausche_mikro(neu);
        drop(griff);
        drop(alt);
        // Ein neues Mikrofon hat einen neuen Monitor-Ring.
        self.mithoeren_neu_verbinden();
        // Der Rückkanal gehörte dem alten Eingangsring, und `leere_aufnahme_rueckkanal`
        // läuft hier nicht, weil der Audio-Griff gar nicht getauscht wird.
        let weggeworfen = self.leere_mikro_rueckkanal();
        if weggeworfen > 0 {
            // Voll qualifiziert: `state.rs` importiert `tracing` sonst nirgends.
            tracing::info!(
                griffe = weggeworfen,
                "Mikrofon-Rückkanal geleert — die Griffe gehörten zum alten Eingangsring"
            );
        }
        // Ein Eingang, der nicht kommt, ist ein Fehler des Befehls — anders
        // als beim Start, wo die Engine trotzdem läuft. Wer gerade auf
        // „Übernehmen" geklickt hat, will den Grund sehen und nicht raten.
        Ok(ergebnis)
    }

    /// Was ein Deck fuehrt: seine Tonspur oder seinen Sequenzer.
    pub fn deck_inhalt(&self, deck: DeckId) -> crate::server::protocol::Deckinhalt {
        self.mischung().deck_inhalt[deck.index()]
    }

    /// Merkt sich, was ein Deck fuehrt.
    ///
    /// Gespiegelt wird an derselben Stelle, an der der Befehl in den Ring geht —
    /// nicht aus der Telemetrie.
    pub fn setze_deck_inhalt(&self, deck: DeckId, inhalt: crate::server::protocol::Deckinhalt) {
        let mut halter = self
            .mischung
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let gewechselt = halter.deck_inhalt[deck.index()] != inhalt;
        halter.deck_inhalt[deck.index()] = inhalt;
        if gewechselt {
            self.merke_mischungswechsel();
        }
        drop(halter);
        if gewechselt {
            self.effektfolgen.deck_sequenzer_gewechselt(deck);
            let seq = self.seq(Seqadresse::Deck(deck));
            seq.neue_seq_muster_generation();
            for stimme in crate::audio::Stimme::alle_bis(crate::audio::MAX_STIMMEN) {
                seq.neue_seq_clip_generation(stimme);
            }
        }
    }

    /// Alle sechzehn auf einmal — fuer die Momentaufnahme.
    pub fn deck_inhalte(&self) -> [crate::server::protocol::Deckinhalt; MAX_KANAELE] {
        self.mischung().deck_inhalt
    }

    /// Der Effekt-Slot am Master.
    pub fn effekt(&self) -> crate::server::protocol::EffektBericht {
        *self
            .effekt
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    pub fn setze_effekt(&self, e: crate::server::protocol::EffektBericht) {
        let mut halter = self
            .effekt
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        *halter = e;
    }

    /// Merkt sich, was gerade in einem Deck liegt.
    pub fn setze_track_info(&self, deck: DeckId, info: Option<super::protocol::TrackInfo>) {
        let mut halter = self
            .track_infos
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = info;
        self.track_stand.fetch_add(1, Ordering::Relaxed);
    }

    /// Merkt sich den Bibliothekspfad dessen, was gerade im Deck liegt.
    pub fn setze_deck_pfad(&self, deck: DeckId, pfad: Option<String>) {
        let mut halter = self
            .deck_pfade
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = pfad;
        drop(halter);
        // Die Marken gehören dem Titel: Wer einen neuen lädt, füllt sie danach aus der
        // Bibliothek.
        self.setze_titel_marken(deck, Vec::new());
    }

    /// Setzt den Markenspiegel eines Decks.
    pub fn setze_titel_marken(&self, deck: DeckId, marken: Vec<crate::bibliothek::TitelMarke>) {
        let mut halter = self
            .titel_marken
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = marken;
    }

    /// Der Markenspiegel eines Decks. Der Statusbericht liest ihn über
    /// [`AppState::titel_lage`]; dieser Einzelweg dient den Tests.
    #[cfg(test)]
    pub fn titel_marken(&self, deck: DeckId) -> Vec<crate::bibliothek::TitelMarke> {
        let halter = self
            .titel_marken
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()].clone()
    }

    /// Erneuert den Spiegel jedes Decks, auf dem dieser Titel liegt, und nennt diese
    /// Decks. Eine Folge des einen Titels, kein Mehrdeckbefehl.
    pub fn titel_marken_verteilen(
        &self,
        pfad: &str,
        marken: &[crate::bibliothek::TitelMarke],
    ) -> Vec<DeckId> {
        let decks: Vec<DeckId> = {
            let pfade = self
                .deck_pfade
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            DeckId::alle()
                .into_iter()
                .filter(|d| pfade[d.index()].as_deref() == Some(pfad))
                .collect()
        };
        for d in &decks {
            self.setze_titel_marken(*d, marken.to_vec());
        }
        decks
    }

    /// Je Deck: die Marken seines Titels und die anderen Decks mit demselben Titel.
    /// Einmal je Statusbericht, unter je einem Schloss; alloziert nur, wo es etwas zu
    /// sagen gibt.
    fn titel_lage(&self) -> TitelLage {
        let pfade = self
            .deck_pfade
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let marken = self
            .titel_marken
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        std::array::from_fn(|i| {
            let auch_auf = match pfade[i].as_deref() {
                Some(p) => DeckId::alle()
                    .into_iter()
                    .filter(|d| d.index() != i && pfade[d.index()].as_deref() == Some(p))
                    .collect(),
                None => Vec::new(),
            };
            (marken[i].clone(), auch_auf)
        })
    }

    pub fn deck_pfad(&self, deck: DeckId) -> Option<String> {
        let halter = self
            .deck_pfade
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()].clone()
    }

    /// Der Zählerstand dessen, was in den Decks liegt.
    pub fn track_stand(&self) -> u32 {
        self.track_stand.load(Ordering::Relaxed)
    }

    /// Angaben genau eines geladenen Decks, ohne die anderen zu kopieren.
    pub fn track_info(&self, deck: DeckId) -> Option<super::protocol::TrackInfo> {
        self.track_infos
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]
        .clone()
    }

    /// Was in den Decks liegt, für eine Oberfläche, die gerade dazukommt.
    pub fn track_infos(&self) -> Vec<(DeckId, super::protocol::TrackInfo)> {
        let halter = self
            .track_infos
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        DeckId::alle()
            .into_iter()
            .filter_map(|d| halter[d.index()].clone().map(|i| (d, i)))
            .collect()
    }

    /// Arbeitet auf der Bibliothek, solange der Lock gehalten wird.
    ///
    /// Ein Zugriff über einen Abschluss statt eines Getters: So kann der Lock
    /// nicht versehentlich über einen `await` hinweg gehalten werden — das
    /// blockierte den ganzen Executor.
    pub fn mit_bibliothek<T>(&self, f: impl FnOnce(&mut crate::bibliothek::Bibliothek) -> T) -> T {
        let mut halter = self
            .bibliothek
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        f(&mut halter)
    }

    /// Speichert die Bibliothek — das Schloss nur fuer die Rechnung.
    ///
    /// Das Schreiberschloss ordnet die komplette Aufnahme eines Stands.
    pub fn speichere_bibliothek(&self) -> Result<(), String> {
        self.speichere_bibliothek_mit(crate::bestandsdatei::ersetze)
    }

    /// Speichert die Bibliothek, ohne dass der Rufer auf die Platte wartet — für Hotcues: Ihr Griff steht in der
    /// Empfangsschleife der Verbindung, und durchgeschrieben wird in Millisekunden, unter Last in Zehnteln.
    pub fn speichere_bibliothek_nebenher(&self) {
        if self.bib_wartet.swap(true, Ordering::AcqRel) {
            return;
        }
        let bestand = Arc::clone(&self.bibliothek);
        let ordnung = Arc::clone(&self.bib_schreiber);
        let wartet = Arc::clone(&self.bib_wartet);
        let offen = Arc::clone(&self.bib_offen);
        let faden = std::thread::Builder::new()
            .name("bibliothek".into())
            .spawn(move || {
                schreibe_marken(
                    &bestand,
                    &ordnung,
                    &wartet,
                    &offen,
                    crate::bestandsdatei::ersetze,
                    marken_pause,
                );
            });
        if let Err(e) = faden {
            tracing::warn!(fehler = %e, "Kein Faden für die Bibliothek; sie wird hier geschrieben");
            if let Err(e) = self.speichere_bibliothek() {
                tracing::warn!(fehler = %e, "Marken nicht gespeichert");
                *self.bib_offen.lock().unwrap_or_else(|v| v.into_inner()) = Some(markensatz(&e));
                // Hier versucht es niemand weiter: Der nächste Hotcue muss einen neuen Faden bekommen.
                self.bib_wartet.store(false, Ordering::Release);
            }
        }
    }

    pub fn marken_offen(&self) -> Option<String> {
        self.bib_offen
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .clone()
    }

    /// Vor dem Ende des Prozesses: auf einen laufenden Schreiber warten und nachholen, was noch wartet.
    fn bibliothek_zu_ende(&self) {
        let offen = {
            let _ordnung = self
                .bib_schreiber
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            self.bib_wartet.load(Ordering::Acquire)
        };
        if offen && let Err(e) = self.speichere_bibliothek() {
            tracing::warn!(fehler = %e, "Marken vor dem Ende nicht gespeichert");
        }
    }

    /// Wie [`Self::speichere_bibliothek`], aber mit eigenem Schreiber.
    ///
    /// Die Naht fuer den Test: Er schiebt einen Schreiber hinein, der auf ein
    /// Signal wartet, und prueft von einem zweiten Thread aus, dass das
    /// Bibliotheks-Schloss waehrenddessen frei ist. Ohne diese Naht liesse
    /// sich die Regel nur ueber eine Stoppuhr an einer echten Platte
    /// pruefen — und das waere eine Aussage ueber die Platte.
    pub fn speichere_bibliothek_mit(
        &self,
        schreiber: impl FnOnce(&std::path::Path, &str) -> Result<(), String>,
    ) -> Result<(), String> {
        schreibe_bibliothek(
            &self.bibliothek,
            &self.bib_schreiber,
            &self.bib_wartet,
            &self.bib_offen,
            schreiber,
        )
    }

    /// Die Pfade aller Bibliothekseinträge.
    ///
    /// Gebraucht von der Pfadprüfung in `ws.rs`.
    ///
    /// Gibt eine Kopie zurück und keinen Verweis: Der Lock darf diese Funktion nicht
    /// überleben, sonst hielte ihn der Aufrufer über ein `await` hinweg und blockierte
    /// den Executor.
    pub fn wurzeln(&self) -> Vec<PathBuf> {
        self.wurzeln
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .clone()
    }

    /// Erklärt einen Ordner zur Wurzel — nur für Tests. Die Engine bekommt
    /// ihre Wurzeln beim Start; ein Befehl, der zur Laufzeit Wurzeln
    /// dazugibt, wäre genau das Loch, das `pfad_erlaubt` schliesst.
    #[cfg(test)]
    pub fn erlaube_wurzel(&self, ordner: PathBuf) {
        self.wurzeln
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .push(ordner);
    }

    pub fn bibliothek_eintraege(&self) -> Vec<String> {
        self.mit_bibliothek(|b| b.eintraege.iter().map(|e| e.pfad.clone()).collect())
    }

    /// Meldet eine Stapelanalyse an. `false` heisst: es laeuft schon eine.
    ///
    /// Anmelden und Pruefen in einem Schritt (`compare_exchange`), nicht
    /// „fragen, dann setzen": Zwei Befehle, die im selben Augenblick
    /// eintreffen, wuerden sonst beide ein `false` lesen und beide starten.
    pub fn stapel_beginnen(&self) -> bool {
        let mut stand = self.stapel_stand.lock().unwrap_or_else(|v| v.into_inner());
        if self
            .stapel_laeuft
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return false;
        }
        self.stapel_abbruch.store(false, Ordering::Release);
        *stand = crate::server::protocol::BibliothekAnalyseStand {
            lauf: stand.lauf.saturating_add(1),
            laeuft: true,
            ..Default::default()
        };
        true
    }

    /// Gibt den Stapel wieder frei. Muss auch nach einem Absturz laufen.
    pub fn stapel_beenden(&self) {
        let mut stand = self.stapel_stand.lock().unwrap_or_else(|v| v.into_inner());
        stand.laeuft = false;
        stand.pfad = None;
        stand.abgebrochen = self.stapel_soll_abbrechen();
        self.stapel_laeuft.store(false, Ordering::Release);
    }

    pub fn stapel_stand(&self) -> crate::server::protocol::BibliothekAnalyseStand {
        self.stapel_stand
            .lock()
            .unwrap_or_else(|v| v.into_inner())
            .clone()
    }

    pub fn stapel_fortschritt(&self, fertig: usize, gesamt: usize, pfad: Option<String>) {
        let mut stand = self.stapel_stand.lock().unwrap_or_else(|v| v.into_inner());
        stand.fertig = fertig;
        stand.gesamt = Some(gesamt);
        stand.pfad = pfad;
    }

    /// Bittet den laufenden Stapel aufzuhoeren. Ohne Lauf ist es ein No-op —
    /// `stapel_beginnen` raeumt das Flag vor dem naechsten Lauf weg.
    pub fn stapel_abbrechen(&self) {
        self.stapel_abbruch.store(true, Ordering::Release);
    }

    /// Prüfen und Abbruchbit setzen unter dem Start-/Ende-Schloss.
    pub fn stapel_abbrechen_wenn(&self, lauf: Option<u64>) -> bool {
        let stand = self.stapel_stand.lock().unwrap_or_else(|v| v.into_inner());
        if lauf.is_some_and(|l| l != stand.lauf) {
            return false;
        }
        self.stapel_abbruch.store(true, Ordering::Release);
        true
    }

    pub fn stapel_soll_abbrechen(&self) -> bool {
        self.stapel_abbruch.load(Ordering::Acquire)
    }

    /// Was an den Reglern steht, für die Antwort auf `getSettings`.
    pub fn mischung(&self) -> Mischung {
        let halter = self
            .mischung
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        *halter
    }

    /// Wonach die Trefferliste geordnet wird.
    pub fn bib_sortierung(&self) -> (crate::bibliothek::Sortierung, bool) {
        self.bib_sortierung
            .lock()
            .map(|s| *s)
            .unwrap_or((crate::bibliothek::Sortierung::Name, false))
    }

    /// Merkt sich die Ordnung fuer alle weiteren Antworten.
    pub fn setze_bib_sortierung(&self, nach: crate::bibliothek::Sortierung, absteigend: bool) {
        if let Ok(mut s) = self.bib_sortierung.lock() {
            *s = (nach, absteigend);
        }
    }

    /// Der gemerkte Insert-Slot eines Kanals.
    pub fn kanal_effekt(&self, deck: DeckId) -> crate::server::protocol::KanalEffektBericht {
        self.kanal_effekt
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]
    }

    /// Alle sechzehn — fuer den Bericht und den Neuaufbau.
    pub fn kanal_effekte(&self) -> [crate::server::protocol::KanalEffektBericht; MAX_KANAELE] {
        *self
            .kanal_effekt
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Der gemerkte Mithoer-Wunsch.
    pub fn mithoeren(&self) -> Mithoerwunsch {
        self.mischung().mithoeren
    }

    /// Zieht den Spiegel nach, nachdem der Befehl im Ring liegt.
    pub fn setze_kanal_effekt(
        &self,
        deck: DeckId,
        neu: crate::server::protocol::KanalEffektBericht,
    ) {
        if let Ok(mut e) = self.kanal_effekt.lock() {
            e[deck.index()] = neu;
        }
    }

    /// Setzt nur Tempo und Bezug eines Kanal-Slots.
    ///
    /// Für den Echo-Wächter: Er liest den Stand, rechnet, sendet und schreibt zurück,
    /// und dazwischen kann sich der Slot ändern. Hier wird unter demselben Schloss
    /// gelesen und geschrieben, und angefasst werden genau zwei Felder; alles andere
    /// bleibt der Stand, der gerade gilt.
    pub fn setze_kanal_echo_tempo(
        &self,
        deck: DeckId,
        bezug: super::protocol::LoopbasisArt,
        bpm: f64,
    ) {
        if let Ok(mut e) = self.kanal_effekt.lock() {
            e[deck.index()].bpm = bpm;
            e[deck.index()].bpm_bezug = bezug;
        }
    }

    /// Schaltet das Mithoeren.
    ///
    /// Die Raten muessen gleich sein.
    pub fn setze_mithoeren(&self, anlage: bool, kopfhoerer: bool) -> Result<(), String> {
        let griff = self.audio();
        let audio = griff
            .as_ref()
            .ok_or_else(|| "Audio-Ausgabe läuft nicht".to_string())?;
        let will = anlage || kopfhoerer;

        let mut mikro = audio.mikro();
        if will {
            if !mikro.ist_aktiv() {
                return Err(mikro.fehler.clone().unwrap_or_else(|| {
                    "Es ist kein Mikrofon gewählt. Erst im Technik-Panel eines auswählen."
                        .to_string()
                }));
            }
            if mikro.rate != audio.abtastrate {
                return Err(format!(
                    "Mikrofon {} läuft mit {} Hz, die Ausgabe mit {} Hz. \
                     Aufnehmen geht, Mithören nicht: Beide am Rechner auf dieselbe Rate stellen.",
                    mikro.geraet.as_deref().unwrap_or("?"),
                    mikro.rate,
                    audio.abtastrate
                ));
            }
        }

        let mut mischung = self
            .mischung
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let wunsch = &mut mischung.mithoeren;
        if will && !wunsch.ring_uebergeben {
            let ziel_frames = mikro.monitor.ziel_frames;
            let stand = std::sync::Arc::clone(&mikro.stand);
            if let Some(puffer) = mikro.monitor.puffer.take() {
                let ring = crate::audio::eingang::Mithoerring {
                    puffer,
                    ziel_frames,
                    stand,
                };
                // Scheitert die Übergabe, kommt der Griff zurück in seinen Platz. Ohne das
                // wäre die Meldung „noch einmal versuchen" eine Lüge: Beim zweiten Versuch stünde
                // der Platz leer, und die Antwort wäre „Ring nicht verfügbar".
                match audio.mithoerer_verbinden(ring) {
                    Ok(()) => wunsch.ring_uebergeben = true,
                    Err(zurueck) => {
                        mikro.monitor.puffer = Some(zurueck.puffer);
                        return Err(
                            "Der Mithör-Weg ist gerade belegt — noch einmal versuchen.".to_string()
                        );
                    }
                }
            } else {
                return Err("Der Mithör-Ring ist nicht verfügbar.".to_string());
            }
        }

        // Erst der Eingang: Er fuellt, bevor der Mixer liest.
        mikro
            .monitor
            .an
            .store(will, std::sync::atomic::Ordering::Relaxed);
        drop(mikro);

        if !audio.sende(crate::commands::AudioBefehl::MikroWege { anlage, kopfhoerer }) {
            return Err("Befehlspuffer voll — Mithören nicht gesetzt".to_string());
        }
        wunsch.anlage = anlage;
        wunsch.kopfhoerer = kopfhoerer;
        self.merke_mischungswechsel();
        Ok(())
    }

    /// Der Vorverstaerker des Mithoerens, in dB.
    #[cfg(test)]
    pub fn setze_mithoer_gain(&self, db: f32) -> Result<(), String> {
        self.setze_mithoer_gain_mit_beleg(db, None, &mut None)
            .map_err(|(text, _)| text)
    }

    /// Optionaler eigener Messbezug. bool im Fehler kennzeichnet nur den Stream-CAS.
    pub(crate) fn setze_mithoer_gain_mit_beleg(
        &self,
        db: f32,
        own: Option<(u32, u32, u64, bool)>,
        beleg: &mut Option<crate::audio::ReglerQuittung>,
    ) -> Result<(), (String, bool)> {
        let griff = self.audio();
        let audio = griff
            .as_ref()
            .ok_or_else(|| ("Audio-Ausgabe läuft nicht".to_string(), false))?;
        if let Some((_, _, stream, _)) = own
            && audio.stream_generation() != stream
        {
            return Err((
                "Reglermessung: Streamgeneration hat gewechselt".to_string(),
                true,
            ));
        }
        let faktor = crate::audio::dsp::db_zu_linear(db);
        let angenommen = if let Some((sitzung, id, _, produkt)) = own {
            let befehl = crate::commands::AudioBefehl::MikroGain(faktor);
            let resultat = if produkt {
                audio.sende_regler_verfolgt(befehl, sitzung, id)
            } else {
                audio.sende_regler_mit_own_beleg(befehl, sitzung, id)
            };
            let (ok, q) = resultat.unwrap_or((false, None));
            *beleg = q;
            ok
        } else {
            audio.sende(crate::commands::AudioBefehl::MikroGain(faktor))
        };
        if !angenommen {
            return Err((
                "Befehlspuffer voll — Mithör-Pegel nicht gesetzt".to_string(),
                false,
            ));
        }
        self.spiegle(|m| m.mithoeren.db = db);
        Ok(())
    }

    /// Zieht den Spiegel nach.
    ///
    /// Wird erst gerufen, wenn der Befehl geprüft und im Ringbuffer ist.
    pub fn spiegle(&self, f: impl FnOnce(&mut Mischung)) {
        let mut halter = self
            .mischung
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        f(&mut halter);
        self.merke_mischungswechsel();
    }

    /// Nur unter dem Mischungsschloss: Wert, Revision und Urheber gehoeren zusammen.
    fn merke_mischungswechsel(&self) {
        let stand = self
            .mischung_stand
            .fetch_add(1, Ordering::Relaxed)
            .wrapping_add(1);
        // Wer gestellt hat — unter demselben Schloss wie der Stand, damit Zähler und
        // Urheber zusammengehören.
        self.urheber.merke_mischung(stand, super::urheber::jetzt());
    }

    /// Der Zählerstand der Mischung. Steigt bei jeder Änderung.
    pub fn mischung_stand(&self) -> u32 {
        self.mischung_stand.load(Ordering::Relaxed)
    }

    /// Die Mischung, ihr Zählerstand und wer sie seit `gesendet` gestellt hat — eine
    /// Momentaufnahme unter einem Schloss.
    pub fn mischung_mit_urhebern(
        &self,
        gesendet: u32,
    ) -> (Mischung, u32, Vec<super::urheber::Urheber>) {
        let halter = self
            .mischung
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let stand = self.mischung_stand.load(Ordering::Relaxed);
        (
            *halter,
            stand,
            self.urheber.mischung_zwischen(gesendet, stand),
        )
    }

    /// Merkt, wer ein Deck gestellt hat. Erst rufen, wenn der Befehl angenommen und im
    /// Ring ist. Der Urheber ist der, der in dieser Task handelt (`urheber::jetzt`).
    pub fn merke_gestellt(&self, deck: DeckId, art: super::urheber::Stellart) {
        self.urheber.merke(deck, art, super::urheber::jetzt());
    }

    /// Merkt sich Anker und Beat-Abstand eines Decks.
    pub fn setze_beatgrid(&self, deck: DeckId, grid: Option<(f64, f64)>) {
        let mut halter = self
            .beatgrids
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = grid.filter(|(a, i)| a.is_finite() && i.is_finite() && *i > 0.0);
    }

    /// `None` löscht die Angabe — jede freie Schleife tut das.
    pub fn setze_loop_basis(&self, deck: DeckId, basis: Option<super::protocol::Loopbasis>) {
        let mut halter = self
            .loop_basis
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = basis;
    }

    pub fn loop_basis(&self, deck: DeckId) -> Option<super::protocol::Loopbasis> {
        let halter = self
            .loop_basis
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()]
    }

    /// Die Uhr, nach der eine Beat-Schleife ohne Beatgrid rechnet.
    ///
    /// Zuerst das Gesamttempo aus der Master-Karte, sonst das Tempo des
    /// Sequenzers (Vorgabe 128). Beides sind Tempi des Hauses, keine
    /// erkannten Track-BPM — die Oberfläche muss sie als solche zeigen.
    pub fn loop_zeitbasis(&self) -> (super::protocol::LoopbasisArt, f64) {
        let gesamt = self.mischung().tempo_bpm;
        if gesamt.is_finite() && gesamt > 0.0 {
            return (super::protocol::LoopbasisArt::Gesamt, gesamt);
        }
        let seq = self
            .audio()
            .as_ref()
            .map_or(128.0, |h| f64::from(h.telemetrie().seq_bpm()));
        let seq = if seq.is_finite() && seq > 0.0 {
            seq
        } else {
            128.0
        };
        (super::protocol::LoopbasisArt::Sequenzer, seq)
    }

    /// Das Tempo des Sequenzers selbst, in Schlägen je Minute.
    ///
    /// Die Uhr, nach der das Effektpaar der Stimmen rechnet. Anders als
    /// [`AppState::echo_zeitbasis`] braucht es keine Rangfolge und keinen Namen: Der
    /// Sequenzer hat genau ein Tempo, und ein Echo in ihm kann sich auf gar nichts
    /// anderes beziehen.
    pub fn seq_tempo(&self) -> f64 {
        let bpm = self
            .audio()
            .as_ref()
            .map_or(128.0, |h| f64::from(h.telemetrie().seq_bpm()));
        if bpm.is_finite() && bpm > 0.0 {
            bpm
        } else {
            128.0
        }
    }

    /// Der Tempofaktor eines Decks, so wie er gerade klingt.
    ///
    /// Aus der Telemetrie und nicht aus einem Spiegel: Den Faktor setzen
    /// ausser dem Pitch-Fader auch Sync, Nudge, die Tempo-Kopplung und der
    /// Sync-Waechter. Ein eigener Spiegel daneben liefe irgendwann
    /// auseinander — und zwar still.
    pub fn deck_pitch(&self, deck: DeckId) -> f64 {
        let griff = self.audio();
        griff.as_ref().map_or(1.0, |handle| {
            f64::from(handle.telemetrie().decks[deck.index()].pitch())
        })
    }

    /// Der neueste erfolgreich eingereihte Pitch-Wunsch im Steuerpfad.
    ///
    /// Fuer die sichtbare Ist-Anzeige bleibt [`Self::deck_pitch`] richtig.
    /// Rechnet ein nachfolgender Befehl jedoch auf der Ring-Reihenfolge, muss
    /// er diesen Sollwert verwenden; die Callback-Telemetrie darf bis zu eine
    /// Blockperiode hinterherhinken.
    pub fn deck_pitch_ziel(&self, deck: DeckId) -> f64 {
        let wert = f64::from_bits(self.pitch_ziel[deck.index()].load(Ordering::SeqCst));
        if wert.is_finite() && wert > 0.0 {
            wert
        } else {
            1.0
        }
    }

    /// Erst nach einem erfolgreichen `AudioHandle::sende` aufrufen.
    pub fn setze_deck_pitch_ziel(&self, deck: DeckId, faktor: f64) {
        if faktor.is_finite() && faktor > 0.0 {
            self.pitch_ziel[deck.index()].store(faktor.to_bits(), Ordering::SeqCst);
            self.merke_gestellt(deck, super::urheber::Stellart::Tempo);
        }
    }

    /// Der zuletzt eingereihte Laufwunsch eines Decks — für den Neuaufbau, der die Telemetrie nicht fragen darf,
    /// solange ein Transportbefehl im Ring liegt.
    pub fn deck_laeuft_ziel(&self, deck: DeckId) -> LaufWunsch {
        LaufWunsch::aus_byte(self.laeuft_ziel[deck.index()].load(Ordering::SeqCst))
    }

    /// Unter der Steuerfolge gelesen: Wunsch und monotone Auftragsnummer.
    pub fn deck_laeuft_ziel_mit_nummer(&self, deck: DeckId) -> (LaufWunsch, u64) {
        let nummer = self.lauf_wunsch_nummer[deck.index()].load(Ordering::Acquire);
        (self.deck_laeuft_ziel(deck), nummer)
    }

    /// Erst nach atomarer Annahme von Transport und Marke, unter der Steuerfolge.
    pub fn setze_deck_laeuft_ziel(&self, deck: DeckId, wunsch: LaufWunsch, nummer: u64) {
        #[cfg(test)]
        if self.laeuft_ziel_ignorieren.load(Ordering::Relaxed) {
            return;
        }
        self.laeuft_ziel[deck.index()].store(wunsch.zu_byte(), Ordering::Relaxed);
        self.lauf_wunsch_nummer[deck.index()].store(nummer, Ordering::Release);
    }

    #[cfg(test)]
    pub(crate) fn laeuft_ziel_ignorieren_setzen(&self, an: bool) {
        self.laeuft_ziel_ignorieren.store(an, Ordering::Relaxed);
    }

    /// Ein neuer Track (oder keiner) macht den alten Wunsch gegenstandslos.
    fn vergiss_deck_laeuft_ziel(&self, deck: DeckId) {
        self.laeuft_ziel[deck.index()].store(LaufWunsch::Unbekannt.zu_byte(), Ordering::SeqCst);
    }

    /// Auf welches Tempo das Echo eines Kanals rastet.
    ///
    /// Der Kanal kennt sein Tempo — die Summe nicht. Ein Insert im Kanalzug hängt
    /// an genau einem.
    pub fn echo_zeitbasis(&self, deck: DeckId) -> (super::protocol::LoopbasisArt, f64) {
        if let Some((_, intervall)) = self.beatgrid(deck)
            && let Some(bpm) = klingendes_grid_tempo(intervall, self.deck_pitch(deck))
        {
            return (super::protocol::LoopbasisArt::Grid, bpm);
        }
        self.loop_zeitbasis()
    }

    /// Anker und Beat-Abstand eines Decks.
    pub fn beatgrid(&self, deck: DeckId) -> Option<(f64, f64)> {
        let halter = self
            .beatgrids
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()]
    }

    /// Ob Key-Lock an diesem Deck an ist.
    pub fn keylock(&self, deck: DeckId) -> bool {
        self.keylock[deck.index()].load(Ordering::Relaxed)
    }

    pub fn setze_keylock(&self, deck: DeckId, an: bool) {
        self.keylock[deck.index()].store(an, Ordering::Relaxed);
    }

    pub fn sync_master(&self) -> Option<DeckId> {
        *self
            .sync_master
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Bestimmt den Master. `None` hebt die Wahl auf.
    ///
    /// Der WebSocket-Pfad stellt den Pitch vor diesem Zustandswechsel im Audio-Ring
    /// zurück.
    pub fn setze_sync_master(&self, deck: Option<DeckId>) {
        *self
            .sync_master
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner()) = deck;
        if let Some(d) = deck {
            self.setze_sync_dauer(d, false);
            self.beende_korrektur(d);
        }
    }

    /// Ob dieses Deck dauerhaft nachgefuehrt wird.
    pub fn sync_dauer(&self, deck: DeckId) -> bool {
        self.sync_dauer
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]
    }

    pub fn setze_sync_dauer(&self, deck: DeckId, an: bool) {
        self.sync_dauer
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] = an;
    }

    /// Ob dieses Deck dem Gesamttempo folgt.
    pub fn folgt_tempo(&self, deck: DeckId) -> bool {
        self.folgt_tempo[deck.index()].load(Ordering::Relaxed)
    }

    pub fn setze_folgt_tempo(&self, deck: DeckId, an: bool) {
        self.folgt_tempo[deck.index()].store(an, Ordering::Relaxed);
    }

    /// Die Abtastrate des Tracks im Deck. `None`, wenn keiner liegt.
    ///
    /// Positionen gehen als Frames der Datei ueber den Ringbuffer, nicht als
    /// Sekunden — der Callback soll nicht dividieren.
    pub fn deck_rate(&self, deck: DeckId) -> Option<u32> {
        let griff = self.audio();
        let handle = griff.as_ref()?;
        let rate = handle.telemetrie().decks[deck.index()]
            .rate
            .load(Ordering::Relaxed);
        (rate > 0).then_some(rate)
    }

    /// Ob ein Deck gerade spielt.
    ///
    /// Der Sync-Waechter braucht das: Ein pausiertes Deck hat keine Phase, die
    /// wandert. Es nachzuregeln hiesse, seinen Pitch zu verstellen, ohne dass
    /// jemand etwas hoert — und beim naechsten Start liefe es daneben.
    pub fn deck_laeuft(&self, deck: DeckId) -> bool {
        let griff = self.audio();
        let Some(handle) = griff.as_ref() else {
            return false;
        };
        handle.telemetrie().decks[deck.index()]
            .laeuft
            .load(Ordering::Relaxed)
    }

    /// Der Pitch, auf den eine laufende Korrektur zurueckstellen wird.
    ///
    /// `None`, wenn gerade keine laeuft. Wer eine neue Korrektur startet,
    /// waehrend noch eine laeuft, muss diesen Wert nehmen und nicht den
    /// aktuellen Pitch — der ist bereits verstellt, und der Versatz wuerde
    /// sich sonst aufschaukeln.
    pub fn sync_grundpitch(&self, deck: DeckId) -> Option<f64> {
        self.sync_korrektur
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]
        .map(|k| k.grundpitch)
    }

    /// Merkt sich eine begonnene Phasenkorrektur.
    pub fn starte_korrektur(&self, deck: DeckId, grundpitch: f64, dauer_s: f64) {
        let dauer = std::time::Duration::from_secs_f64(
            dauer_s.clamp(0.0, super::sync::KORREKTUR_DAUER_MAX_S),
        );
        self.sync_korrektur
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] = Some(Korrektur {
            grundpitch,
            bis: Instant::now() + dauer,
        });
    }

    /// Vergisst eine laufende Korrektur, ohne den Pitch anzufassen.
    ///
    /// Fuer den Fall, dass das Tempo ohnehin gerade neu gesetzt wird: Dann ist
    /// der gemerkte Grundpitch der alte und darf nicht wiederhergestellt werden.
    pub fn beende_korrektur(&self, deck: DeckId) {
        self.sync_korrektur
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] = None;
    }

    /// Was von einer laufenden Korrektur noch uebrig ist: `(grundpitch,
    /// restzeit_s)`. Die Restzeit wird negativ, wenn sie abgelaufen ist — der
    /// Waechter erkennt daran, dass er zurueckstellen muss.
    pub fn korrektur_rest(&self, deck: DeckId) -> Option<(f64, f64)> {
        let k = self
            .sync_korrektur
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]?;
        let jetzt = Instant::now();
        let rest = if jetzt >= k.bis {
            // `Instant` kann nicht negativ werden; die abgelaufene Zeit wird
            // deshalb ausdruecklich als negative Restzeit ausgedrueckt.
            -(jetzt - k.bis).as_secs_f64()
        } else {
            (k.bis - jetzt).as_secs_f64()
        };
        Some((k.grundpitch, rest))
    }

    /// Liest eine Beatlage aus einem bereits gehaltenen Audio-Griff.
    ///
    /// Der Statusbericht hält seinen Lesegriff über die ganze Momentaufnahme. Unter
    /// Windows darf er in dieser Zeit kein zweites `read()` auf `self.audio` nehmen:
    /// Wartet ein Gerätewechsel als Schreiber, blockiert der zweite Leser hinter ihm,
    /// während der Schreiber auf den ersten Leser wartet.
    fn beatlage_mit_handle(
        &self,
        handle: &AudioHandle,
        deck: DeckId,
    ) -> Option<super::sync::Beatlage> {
        let (anker_s, intervall_s) = self.beatgrid(deck)?;
        let dt = &handle.telemetrie().decks[deck.index()];
        let rate = dt.rate.load(Ordering::Relaxed);
        if rate == 0 {
            return None;
        }
        Some(super::sync::Beatlage {
            position_s: dt.position.load(Ordering::Relaxed) as f64 / f64::from(rate),
            anker_s,
            intervall_s,
            pitch: f64::from(dt.pitch()),
        })
    }

    /// Wo ein Deck gerade auf seinem Beatgrid steht — alles, was die
    /// Sync-Rechnung braucht, an einer Stelle zusammengetragen.
    ///
    /// `None`, wenn kein Beatgrid vorliegt oder gar kein Audio laeuft. Die
    /// Position kommt aus der Telemetrie und ist damit hoechstens einen
    /// Callback alt; das reicht, weil Phasenfehler hier nur durch
    /// Nutzerhandlungen entstehen und nicht durch Uhrendrift.
    pub fn beatlage(&self, deck: DeckId) -> Option<super::sync::Beatlage> {
        let griff = self.audio();
        let handle = griff.as_ref()?;
        self.beatlage_mit_handle(handle, deck)
    }

    /// Beatlage fuer eine auf die Befehlsreihenfolge folgende Temporechnung. Position
    /// und Raster stammen aus der Callbackgeneration; nur der Pitch ist der zuletzt
    /// erfolgreich eingereihte Sollwert.
    pub fn beatlage_fuer_tempo(&self, deck: DeckId) -> Option<super::sync::Beatlage> {
        let mut lage = self.beatlage(deck)?;
        lage.pitch = self.deck_pitch_ziel(deck);
        Some(lage)
    }

    /// Setzt einen Hotcue. `None` löscht ihn.
    pub fn setze_hotcue(&self, deck: DeckId, index: usize, position_s: Option<f64>) -> bool {
        if index >= ANZAHL_HOTCUES {
            return false;
        }
        let mut halter = self
            .hotcues
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()][index] = position_s.filter(|p| p.is_finite() && *p >= 0.0);
        true
    }

    /// Die Position eines Hotcues, sofern gesetzt.
    pub fn hotcue(&self, deck: DeckId, index: usize) -> Option<f64> {
        if index >= ANZAHL_HOTCUES {
            return None;
        }
        let halter = self
            .hotcues
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()][index]
    }

    /// Alle Hotcues eines Decks, für den Statusbericht.
    pub fn hotcues(&self, deck: DeckId) -> [Option<f64>; ANZAHL_HOTCUES] {
        let halter = self
            .hotcues
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()]
    }

    /// Löscht alle Hotcues eines Decks — beim Entladen eines Tracks.
    ///
    /// Und den Cue-Punkt: Er gehört wie die Hotcues zum Track. Laden und Entladen gehen beide hier durch;
    /// danach ist der Cue-Punkt wieder der Trackanfang und kein Knopf mehr gehalten.
    pub fn loesche_hotcues(&self, deck: DeckId) {
        let mut halter = self
            .hotcues
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()] = [None; ANZAHL_HOTCUES];
        drop(halter);
        self.setze_cue_punkt(deck, None);
        self.setze_cue_haelt(deck, false);
    }

    /// Der Cue-Punkt eines Decks in Sekunden, `None`: der Trackanfang.
    pub fn cue_punkt(&self, deck: DeckId) -> Option<f64> {
        self.cue_punkte
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()]
    }

    /// Setzt den Cue-Punkt; `None` oder ein ungültiger Wert machen ihn wieder zum Trackanfang.
    pub fn setze_cue_punkt(&self, deck: DeckId, position_s: Option<f64>) {
        self.cue_punkte
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())[deck.index()] =
            position_s.filter(|p| p.is_finite() && *p >= 0.0);
    }

    /// Ob der Cue-Knopf gehalten wird.
    pub fn cue_haelt(&self, deck: DeckId) -> bool {
        self.cue_haelt[deck.index()].load(Ordering::SeqCst)
    }

    /// Nur nach der Annahme des Befehls, der das Halten beginnt oder beendet. Wer haelt, ist die Sitzung der
    /// laufenden Task; ohne ausgewiesene Sitzung (HTTP, Engine) bleibt es 0 und kein Abriss laesst dieses Halten los.
    pub fn setze_cue_haelt(&self, deck: DeckId, an: bool) {
        let halter = match (an, super::urheber::jetzt()) {
            (true, super::urheber::Urheber::Sitzung(s)) => s,
            _ => 0,
        };
        self.cue_halter[deck.index()].store(halter, Ordering::SeqCst);
        self.cue_haelt[deck.index()].store(an, Ordering::SeqCst);
    }

    /// Die Decks, deren Cue-Knopf diese Sitzung gerade haelt - fuer das Loslassen beim Verbindungsabriss.
    pub fn cue_gehalten_von(&self, sitzung: u32) -> Vec<DeckId> {
        if sitzung == 0 {
            return Vec::new();
        }
        DeckId::alle()
            .into_iter()
            .filter(|d| {
                self.cue_haelt(*d) && self.cue_halter[d.index()].load(Ordering::SeqCst) == sitzung
            })
            .collect()
    }

    /// Holt Bytes und Herkunft unter demselben Schloss.
    pub(super) fn deck_wellenstand(&self, deck: DeckId) -> Option<Deckwelle> {
        let halter = self
            .wellenformen
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        halter[deck.index()].clone()
    }

    #[cfg(test)]
    pub fn wellenform(&self, deck: DeckId) -> Option<Arc<[u8]>> {
        self.deck_wellenstand(deck).map(|w| w.bytes)
    }

    pub fn ressourcen(&self) -> &crate::ressourcen::broker::Laufzeitbroker {
        &self.ressourcen
    }

    pub(super) fn wellen_cache_bytes(&self) -> u64 {
        self.ressourcen.cachebilanz().bytes
    }

    /// Der vollstaendige Zustandsbericht, sofern Audio laeuft.
    pub fn status(&self) -> Option<Bericht> {
        let griff = self.audio();
        let handle = griff.as_ref()?;
        let t = handle.telemetrie();
        let ereignisse = handle.ereignisstand();

        // Einmal vorab: Der Phasenfehler jedes Decks misst gegen denselben
        // Master. Ihn in der Schleife je Deck neu zu holen hiesse, zwei
        // verschiedene Momentaufnahmen zu vergleichen.
        let master = self.sync_master();
        let master_lage = master.and_then(|m| self.beatlage_mit_handle(handle, m));
        // Ebenfalls einmal: Der Groove wird dreimal gelesen, aber unter einem Schloss.
        let groove = self.seq(Seqadresse::Global).seq_groove();
        // Klangart und Regler gehören zu derselben Momentaufnahme. Zwei
        // Einzelabfragen könnten genau während eines Presetwechsels
        // unterschiedliche Generationen erwischen.
        let (seq_klaenge, seq_klang_werte, seq_presets) =
            self.seq(Seqadresse::Global).seq_klangstand();
        // Die Spurbreite des globalen Sequenzers: Jede Liste je Spur im Bericht ist so
        // lang, und nie kürzer als die Stimmenzahl, die der Callback meldet. Ohne
        // Erweiterung sind das sechzehn.
        let seq_stimmen = t.seq_stimmen.load(Ordering::Relaxed).clamp(1, 255) as u8;
        let seq_breite = self
            .seq(Seqadresse::Global)
            .seq_breite()
            .max(usize::from(seq_stimmen))
            .min(MAX_STIMMEN);

        // Einmal vorab, unter je einem Schloss: die titelgebundenen Marken und welche
        // Decks denselben Titel tragen.
        let mut titel = self.titel_lage();

        let decks = DeckId::alle().map(|d| {
            let (titel_marken, titel_auch_auf) = std::mem::take(&mut titel[d.index()]);
            let dt = &t.decks[d.index()];
            let slip = dt.slip_position();
            let rate = dt.rate.load(Ordering::Relaxed);
            let in_sekunden = |f: u64| {
                if rate == 0 {
                    0.0
                } else {
                    f as f64 / f64::from(rate)
                }
            };
            // Die Grenze des Tempos: dieselbe Funktion, die das Deck im Callback anlegt
            // (`Deck::aktualisiere_schritt`), mit der Rate der Quelle, der Rate des Geräts und dem Key-Lock — der
            // Bericht rechnet sie nicht anders, und im Callback ändert sich dafür nichts. Das gewünschte Tempo
            // bleibt `pitchProzent`; was klingt, ist höchstens die Grenze.
            let keylock = self.keylock(d);
            let wunsch = f64::from(dt.pitch());
            let grenze = crate::deck::pitch_grenze(
                rate,
                t.abtastrate.load(Ordering::Relaxed) as f32,
                keylock,
            );
            let wirksam = grenze.map_or(wunsch, |g| wunsch.min(g));
            // Was die Engine selbst anhält. Dann hat kein Befehl angehalten, sondern die Engine (Trackende,
            // aufgegebenes Warten).
            let (lauf_wunsch, lauf_angefordert) = self.deck_laeuft_ziel_mit_nummer(d);
            let lauf_angewendet = dt.transport_angewendet.load(Ordering::Acquire);
            if lauf_wunsch == LaufWunsch::An
                && lauf_angefordert > 0
                && lauf_angewendet >= lauf_angefordert
                && !dt.laeuft.load(Ordering::Relaxed)
                && dt.hat_track.load(Ordering::Relaxed)
            {
                self.urheber
                    .merke_engine_einmal(d, super::urheber::Stellart::Lauf);
            }
            DeckStatus {
                gestellt: self.urheber.deck(d),
                inhalt: self.deck_inhalt(d),
                deck: d,
                sequenzer: if dt.sequenzer.vorhanden.load(Ordering::Acquire) {
                    let live = &dt.sequenzer;
                    let sp = self.seq(Seqadresse::Deck(d));
                    let groove = sp.seq_groove();
                    let (klaenge, klang_werte, presets) = sp.seq_klangstand();
                    let ketten_laenge = live.ketten_laenge.load(Ordering::Relaxed) as u8;
                    let stimmen = live.stimmen.load(Ordering::Relaxed) as u8;
                    // Jede Liste je Spur so lang wie die Spurbreite, nie kürzer als die Zahl, die der
                    // Callback meldet.
                    let breite = sp.seq_breite().max(usize::from(stimmen)).min(MAX_STIMMEN);
                    let clip_mask = live.clips.load(Ordering::Relaxed);
                    let slot_masks: [u64; crate::audio::SLOTS] =
                        std::array::from_fn(|i| live.belegung_plaetze[i].load(Ordering::Relaxed));
                    Some(SequenzerStatus {
                        spielweisen: spuren_bis(&sp.seq_spielweisen(), breite),
                        laeuft: live.laeuft.load(Ordering::Relaxed)
                            || ereignisse.as_ref().is_some_and(|s| {
                                s.positionen
                                    .iter()
                                    .flatten()
                                    .any(|p| usize::from(p.adresse) == d.index())
                            }),
                        schritt: live.schritt.load(Ordering::Relaxed),
                        bpm: f64::from(f32::from_bits(live.bpm_bits.load(Ordering::Relaxed))),
                        note: live.note.load(Ordering::Relaxed) as u8,
                        muster: spuren_bis(&sp.seq_muster(), breite),
                        noten: sp.seq_noten(),
                        noten_stimmen: spuren_bis(&sp.seq_noten_alle(), breite),
                        gates: sp.seq_gates(),
                        velocity: spuren_bis(&sp.seq_velocity(), breite),
                        ratchets: spuren_bis(&sp.seq_ratchets(), breite),
                        choke: spuren_bis(&sp.seq_choke(), breite),
                        klaenge: klaenge.iter().take(breite).map(|a| a.name()).collect(),
                        klang_werte: spuren_bis(&klang_werte, breite),
                        presets: spuren_bis(&presets, breite),
                        automation: sp.seq_automation().into(),
                        belegung: live.belegung.load(Ordering::Relaxed),
                        clips: clip_mask as u32,
                        clips_hoch: (clip_mask >> 32) as u32,
                        clip_namen: spuren_bis(&sp.seq_clip_namen(), breite),
                        clip_ausschnitte: spuren_bis(&sp.seq_clip_ausschnitte(), breite),
                        platz: live.platz.load(Ordering::Relaxed) as u8,
                        klingt: live.klingt.load(Ordering::Relaxed) as u8,
                        glied: (ketten_laenge > 0)
                            .then(|| live.glied.load(Ordering::Relaxed) as u8),
                        durchlauf: (ketten_laenge > 0)
                            .then(|| live.durchlauf.load(Ordering::Relaxed) as u8),
                        swing: groove.swing,
                        humanize_ms: groove.humanize_ms,
                        humanize_velocity: groove.humanize_velocity,
                        ketten_laenge,
                        kette: sp.seq_kette(),
                        stimmen,
                        belegung_plaetze: std::array::from_fn(|i| slot_masks[i] as u32),
                        belegung_plaetze_hoch: std::array::from_fn(|i| {
                            (slot_masks[i] >> 32) as u32
                        }),

                        kanalzug: sp.seq_kanalzug().mit_breite(breite),
                    })
                } else {
                    None
                },
                // Oder der gemerkte Zeiger. Das Atomic sagt, ob der CALLBACK einen Track hat;
                // `deck_track` sagt, ob der Steuer-Pfad einen ins Deck gelegt hat.
                hat_track: dt.hat_track.load(Ordering::Relaxed)
                    || self.deck_track(d).is_some()
                    || self.deck_stream(d).is_some(),
                transport_angefordert: Some(
                    self.lauf_wunsch_nummer[d.index()].load(Ordering::Acquire),
                ),
                transport_angewendet: Some(dt.transport_angewendet.load(Ordering::Acquire)),
                transport_messung: dt.transport_messung.lies(),
                rest_messung: dt
                    .rest_messung
                    .lies()
                    .filter(|m| m.punkt.stream_generation == handle.stream_generation()),
                laeuft: dt.laeuft.load(Ordering::Relaxed),
                am_ende: dt.am_ende.load(Ordering::Relaxed),
                position_s: in_sekunden(dt.position.load(Ordering::Relaxed)),
                dauer_s: in_sekunden(dt.frames.load(Ordering::Relaxed)),
                track_rate: rate,
                stream_unterlaeufe: dt.stream_unterlaeufe.load(Ordering::Relaxed),
                stream: self.stream_bericht(
                    d,
                    dt.lesekopf(),
                    dt.loop_an.load(Ordering::Relaxed).then(|| {
                        (
                            dt.loop_von.load(Ordering::Relaxed),
                            dt.loop_bis.load(Ordering::Relaxed),
                        )
                    }),
                    t.abtastrate.load(Ordering::Relaxed),
                ),
                hotcues: self.hotcues(d),
                titel_marken,
                titel_auch_auf,
                cue_s: self.cue_punkt(d),
                cue_haelt: self.cue_haelt(d),
                pitch_prozent: (wunsch - 1.0) * 100.0,
                keylock,
                slip: slip.is_some(),
                slip_position_s: slip.map(|frames| {
                    if rate > 0 {
                        frames / f64::from(rate)
                    } else {
                        0.0
                    }
                }),
                pitch_grenze: grenze.map(|g| PitchGrenze {
                    max_prozent: (g - 1.0) * 100.0,
                    grund: "quellrate",
                    begrenzt: wunsch > g + 1e-9,
                }),
                keylock_deckel: dt.keylock_deckel.load(Ordering::Relaxed),
                kanal_effekt: self.kanal_effekt(d),
                // Das klingende Tempo, nicht das gespeicherte: Bei gezogenem Fader läuft der Track
                // schneller, und beim Beatmatching zählt genau diese Zahl — hinter der Grenze
                // der Quelle: Was das Deck nicht spielt, steht hier nicht.
                effektive_bpm: self
                    .beatgrid(d)
                    .map(|(_, intervall)| 60.0 / intervall * wirksam),
                loop_an: dt.loop_an.load(Ordering::Relaxed),
                loop_naht_sanft: dt.loop_naht_sanft.load(Ordering::Relaxed),
                loop_von_s: in_sekunden(dt.loop_von.load(Ordering::Relaxed)),
                loop_bis_s: in_sekunden(dt.loop_bis.load(Ordering::Relaxed)),
                loop_von_frame: dt.loop_von.load(Ordering::Relaxed),
                loop_bis_frame: dt.loop_bis.load(Ordering::Relaxed),
                // Nur die kompakte Plakette; Spuren, Bereich und Pfad liest `GET
                // /seq-transfer?deck=`.
                transfer_quelle: self.seq_transfer.deck_plakette(self, d),
                // Die gemerkte Basis gilt nur, solange die Schleife wirklich
                // läuft. Der CALLBACK sagt das, nicht der Steuer-Pfad — so
                // bleibt keine Beschriftung stehen, wenn die Schleife von
                // selbst endet.
                loop_basis: dt
                    .loop_an
                    .load(Ordering::Relaxed)
                    .then(|| self.loop_basis(d))
                    .flatten(),
                pegel: Kanalpegel {
                    nach_fader: Pegel {
                        spitze: dt.spitze(),
                        rms: dt.rms(),
                        gehalten: dt.gehalten(),
                    },
                    vor_fader: Pegel {
                        spitze: dt.vor_spitze(),
                        rms: dt.vor_rms(),
                        gehalten: dt.vor_gehalten(),
                    },
                },
                // Was der Kanalzug wirklich anlegt - aus dem Callback, nicht aus dem Spiegel der Hand.
                kanal_wirksam: dt.kanal_wirksam().map(|(fader, crossfader, send)| {
                    crate::server::protocol::KanalWirksam {
                        fader,
                        crossfader,
                        send,
                    }
                }),
                sync_master: master == Some(d),
                sync_dauer: self.sync_dauer(d),
                sync_stueck: self.am_stueck.haengt(d),
                folgt_tempo: self.folgt_tempo(d),
                // Nur wenn es einen Master gibt, er nicht dieses Deck ist und beide ein Beatgrid haben. Sonst
                // `null` — kein Strich fuer etwas, das es nicht gibt.
                phasenfehler_ms: if self.am_stueck.haengt(d) {
                    super::deckstueck::lagen(self, handle, d)
                } else {
                    master_lage
                        .filter(|_| master != Some(d))
                        .zip(self.beatlage_mit_handle(handle, d))
                }
                .and_then(|(m, eigen)| super::sync::phasenfehler_s(&m, &eigen).ok())
                .map(|s| s * 1000.0),
            }
        });

        let abtastrate = t.abtastrate.load(Ordering::Relaxed);
        let frames = t.puffer_frames.load(Ordering::Relaxed);
        let aufnahme = self.aufnahme_status_mit_handle(Some(handle));
        // Der Limiter fügt seine Verzögerung sichtbar zur gemessenen Latenz hinzu. Eine
        // Latenz, die man nicht sieht, lässt Wellenform und Ton auseinanderlaufen.
        let mischung = self.mischung();
        let master_aus = t.master_ausgang();
        let limiter_ms = crate::audio::master::ausgang_latenz_ms(
            abtastrate as f32,
            master_aus.modus,
            mischung.limiter,
        );
        let ausgang_dsp_ms = crate::audio::master::ausgang_latenz_mit_qualitaet_ms(
            abtastrate as f32,
            master_aus.modus,
            mischung.limiter,
            master_aus.qualitaet,
        );
        let oversampling_ms = (ausgang_dsp_ms - limiter_ms).max(0.0);
        let (cue_aus_block, cue_aus_gehalten) = t.cue_ausgang();
        let (booth_aus_block, booth_aus_gehalten) = t.booth_ausgang();
        let entsorgung = crate::audio::entsorgung_stand();

        Some(Bericht {
            aktive_kanaele: self.aktive_kanaele(),
            schnitt: self.schnitt_status(handle),
            audio: AudioStatus {
                stream_generation: handle.stream_generation(),
                dateivorschau: super::vorhoeren::bericht(self, handle),
                stereo: t.stereo.lies().map(Into::into),
                mono_vorschau: t.mono_vorschau.load(Ordering::Relaxed),
                // Derselbe Block wie `stereo`, hinter der Mono-Faltung.
                mono_abgriff: t
                    .mono_abgriff
                    .lies()
                    .filter(|s| s.frames > 0)
                    .map(Into::into),
                ton_an: t.ton_an.load(Ordering::Relaxed),
                abtastrate,
                kanaele: t.kanaele.load(Ordering::Relaxed),
                puffer_frames: frames,
                periode_ms: if abtastrate > 0 {
                    frames as f32 / abtastrate as f32 * 1000.0
                } else {
                    0.0
                },
                ausgabelatenz_ms: t.ausgabelatenz_us.load(Ordering::Relaxed) as f32 / 1000.0
                    + limiter_ms
                    + oversampling_ms,
                vorrat_ms: t.takt.vorrat_ms(),
                limiter_latenz_ms: limiter_ms,
                oversampling_latenz_ms: oversampling_ms,
                master_modus: master_aus.modus,
                master_qualitaet: master_aus.qualitaet,
                master_qualitaetswechsel: master_aus.qualitaetswechsel_laeuft,
                master_oversampling_aktiv: master_aus.oversampling_aktiv,
                master_vor_peak: master_aus.vor_peak,
                master_nach_peak: master_aus.nach_peak,
                limiter_reduktion_db: -20.0 * (1.0 - master_aus.reduktion).max(1e-6).log10(),
                last: t.last(),
                last_spitze: t.last_spitze(),
                xruns: t.xruns.load(Ordering::Relaxed),
                // Der Kanal, an dem ein Ausgabe-Aussetzer überhaupt zu sehen ist. Gerechnet wird
                // im Steuer-Thread; der Callback hat nur gezählt.
                takt: {
                    let f = t.takt.lies();
                    crate::server::protocol::TaktStatus {
                        periode_ms: f.periode_ms,
                        luecke_max_ms: f.luecke_max_ms,
                        luecken15: f.luecken15,
                        luecken2: f.luecken2,
                        deadline_ueberschreitungen: f.deadline_ueberschreitungen,
                        dauer_max_ms: f.dauer_max_ms,
                        dauer_median_ms: f.dauer_median_ms,
                        dauer_p95_ms: f.dauer_p95_ms,
                        dauer_p99_ms: f.dauer_p99_ms,
                        dauer_p999_ms: f.dauer_p999_ms,
                        frames_min: f.frames_min,
                        frames_max: f.frames_max,
                        fenster: f.fenster,
                        befehle_stau: f.befehle_stau,
                        bedien_ms: f.bedien_ms,
                        bedien_max_ms: f.bedien_max_ms,
                        bedien_alter_ms: f.bedien_alter_ms,
                    }
                },
                aufnahme_laeuft: aufnahme.is_some(),
                aufnahme_id: aufnahme.map(|a| a.3),
                aufnahme_frames: aufnahme.map_or(0, |a| a.0),
                aufnahme_verworfen: aufnahme.map_or(0, |a| a.1),
                // Nicht map_or(0): Der Recorder ist nach Stop herausgenommen.
                master_aufnahme_verworfen: handle.aufnahme_verworfen.load(Ordering::Relaxed),
                aufnahme_dateien: aufnahme.map_or(0, |a| a.2),
                // Woraus — eine andere Frage als „wie weit" darüber, und deshalb eine eigene
                // Auskunft.
                aufnahme_quelle: self.aufnahme_quelle(),
                aufnahme_fehler: self.aufnahme_fehler(),
                herzschlag: t.herzschlag.load(Ordering::Relaxed),
                fehler_zaehler: t.fehler_zaehler.load(Ordering::Relaxed),
                letzter_fehler: match t.letzter_fehler.load(Ordering::Relaxed) {
                    crate::audio::fehlercode::KEINER => None,
                    code => Some(crate::audio::fehlercode::klartext(code).to_string()),
                },
                verworfene_befehle: t.verworfene_befehle.load(Ordering::Relaxed),
                // Die Entsorgung des Callbacks: zwei Zähler im Callback, einmal gelesen — ein Lesen je Feld könnte
                // zwei verschiedene Stände mischen. Prozessweit, nicht aus der Telemetrie: Sie überleben den Austausch
                // des Griffs.
                entsorgung_gebremst: entsorgung.gebremst,
                muell_belegt_max: entsorgung.muell_belegt_max,
                // Nicht aus der Telemetrie: Der Neuaufbau ist Steuer-Pfad, und sein Zustand
                // überlebt genau das, was die Telemetrie nicht überlebt — den Austausch des
                // Griffs.
                neuaufbau: self.neuaufbau_bericht(),
                master_ausgang: Ausgangsspitzen::aus_messung(
                    master_aus.true_peak_block,
                    master_aus.true_peak_gehalten,
                ),
            },
            decks,
            sequenzer: {
                let clip_mask = t.seq_clips.load(Ordering::Relaxed);
                let slot_masks: [u64; crate::audio::SLOTS] =
                    std::array::from_fn(|i| t.seq_belegung_plaetze[i].load(Ordering::Relaxed));
                SequenzerStatus {
                    spielweisen: spuren_bis(
                        &self.seq(Seqadresse::Global).seq_spielweisen(),
                        seq_breite,
                    ),
                    laeuft: t.seq_laeuft.load(Ordering::Relaxed)
                        || ereignisse.as_ref().is_some_and(|s| {
                            s.positionen.iter().flatten().any(|p| p.adresse == 255)
                        }),
                    schritt: t.seq_schritt.load(Ordering::Relaxed),
                    bpm: f64::from(t.seq_bpm()),
                    note: t.seq_note.load(Ordering::Relaxed).clamp(0, 127) as u8,
                    muster: spuren_bis(&self.seq(Seqadresse::Global).seq_muster(), seq_breite),
                    noten: self.seq(Seqadresse::Global).seq_noten(),
                    noten_stimmen: spuren_bis(
                        &self.seq(Seqadresse::Global).seq_noten_alle(),
                        seq_breite,
                    ),
                    gates: self.seq(Seqadresse::Global).seq_gates(),
                    velocity: spuren_bis(&self.seq(Seqadresse::Global).seq_velocity(), seq_breite),
                    // Ratchet und Choke aus dem Spiegel, wie Velocity und Noten.
                    ratchets: spuren_bis(&self.seq(Seqadresse::Global).seq_ratchets(), seq_breite),
                    choke: spuren_bis(&self.seq(Seqadresse::Global).seq_choke(), seq_breite),
                    klaenge: seq_klaenge
                        .iter()
                        .take(seq_breite)
                        .map(|a| a.name())
                        .collect(),
                    klang_werte: spuren_bis(&seq_klang_werte, seq_breite),
                    presets: spuren_bis(&seq_presets, seq_breite),
                    automation: self.seq(Seqadresse::Global).seq_automation().into(),
                    belegung: t.seq_belegung.load(Ordering::Relaxed),
                    // Die Maske kommt aus dem CALLBACK - er allein weiss, was
                    // wirklich aufliegt. Die Namen daneben sind Beschriftung.
                    clips: clip_mask as u32,
                    clips_hoch: (clip_mask >> 32) as u32,
                    clip_namen: spuren_bis(
                        &self.seq(Seqadresse::Global).seq_clip_namen(),
                        seq_breite,
                    ),
                    clip_ausschnitte: spuren_bis(
                        &self.seq(Seqadresse::Global).seq_clip_ausschnitte(),
                        seq_breite,
                    ),
                    platz: t.seq_platz.load(Ordering::Relaxed).min(255) as u8,
                    klingt: t.seq_klingt.load(Ordering::Relaxed).min(255) as u8,
                    // Ohne Kette gibt es kein Glied - dann steht dort `null` und kein Strich fuer
                    // etwas, das es nicht gibt.
                    glied: (t.seq_ketten_laenge.load(Ordering::Relaxed) > 0)
                        .then(|| t.seq_glied.load(Ordering::Relaxed).min(255) as u8),
                    durchlauf: (t.seq_ketten_laenge.load(Ordering::Relaxed) > 0)
                        .then(|| t.seq_durchlauf.load(Ordering::Relaxed).min(255) as u8),
                    // Swing und Humanize aus dem Spiegel: Sie aendern sich nur bei Reglerbewegung, und
                    // drei Atomics dafuer waeren dieselbe Verschwendung wie sechzehn fuer die
                    // Schrittnoten.
                    swing: groove.swing,
                    humanize_ms: groove.humanize_ms,
                    humanize_velocity: groove.humanize_velocity,
                    // Die Laenge kommt aus dem Callback - er allein weiss, wie viele Glieder wirklich
                    // laufen. Der Inhalt kommt aus dem Spiegel, wie Muster, Noten und Velocity auch:
                    // Sechzehn Paare zehnmal je Sekunde aus dem Callback zu melden waere
                    // Verschwendung.
                    ketten_laenge: t.seq_ketten_laenge.load(Ordering::Relaxed).min(255) as u8,
                    kette: self.seq(Seqadresse::Global).seq_kette(),
                    // Stimmenzahl und Platzbelegung aus dem CALLBACK: Er allein weiss, wie viele
                    // Stimmen wirklich gerechnet werden und welche Reihe irgendwo etwas traegt.
                    stimmen: seq_stimmen,
                    belegung_plaetze: std::array::from_fn(|i| slot_masks[i] as u32),
                    belegung_plaetze_hoch: std::array::from_fn(|i| (slot_masks[i] >> 32) as u32),

                    kanalzug: SeqKanalzug::aus_mischung(&self.mischung()).mit_breite(seq_breite),
                }
            },
            effekt: self.effekt(),
            master: Pegel {
                spitze: t.master_spitze(),
                rms: t.master_rms(),
                gehalten: t.master_gehalten(),
            },
            // Der Kopfhörerweg. Die drei Driftzähler kommen aus dem Cue-Ring, der Pegel aus
            // der Telemetrie — beide laufend, deshalb stehen sie im Bericht und nicht in
            // `einstellungen`.
            cue: CueStatus {
                pegel: Pegel {
                    spitze: t.cue_spitze(),
                    rms: t.cue_rms(),
                    gehalten: t.cue_gehalten(),
                },
                unterlauf: handle.cue().stand.unterlauf.load(Ordering::Relaxed),
                ueberlauf: handle.cue().stand.ueberlauf.load(Ordering::Relaxed),
                ausgleich: handle.cue().stand.ausgleich.load(Ordering::Relaxed),
                ausgang: Ausgangsspitzen::aus_messung(cue_aus_block, cue_aus_gehalten),
                // Die Absage steht auch hier, nicht nur in `einstellungen`: Im Bericht ist sie von jetzt.
                fehler: handle.cue().stoerung(),
                // Die Diagnose des zweiten Streams.
                notbremse: handle.cue().stand.notbremse.load(Ordering::Relaxed),
                einschwingen: handle.cue().stand.einschwingen.load(Ordering::Relaxed),
                luecke_max_us: handle.cue().stand.luecke_max_us.load(Ordering::Relaxed),
                // Die Lücke nur im Betrieb.
                luecke_max_betrieb_us: handle
                    .cue()
                    .stand
                    .luecke_max_betrieb_us
                    .load(Ordering::Relaxed),
            },
            // Und der Booth-Weg daneben. Ein klassischer RMS-Balken bleibt ausgespart; der
            // finale Sample- und True-Peak hinter dem Booth-Regler liefert neue Information.
            booth: BoothStatus {
                unterlauf: handle.booth().stand.unterlauf.load(Ordering::Relaxed),
                ueberlauf: handle.booth().stand.ueberlauf.load(Ordering::Relaxed),
                ausgleich: handle.booth().stand.ausgleich.load(Ordering::Relaxed),
                ausgang: Ausgangsspitzen::aus_messung(booth_aus_block, booth_aus_gehalten),
                fehler: handle.booth().stoerung(),
                notbremse: handle.booth().stand.notbremse.load(Ordering::Relaxed),
                einschwingen: handle.booth().stand.einschwingen.load(Ordering::Relaxed),
                luecke_max_us: handle.booth().stand.luecke_max_us.load(Ordering::Relaxed),
                luecke_max_betrieb_us: handle
                    .booth()
                    .stand
                    .luecke_max_betrieb_us
                    .load(Ordering::Relaxed),
            },
            // Und der Mikrofon-Eingang. Er steht im Bericht und nicht in `einstellungen`, weil
            // er als einziger Strom im Betrieb wechselt, ohne dass ein Rebuild eine neue
            // `einstellungen`-Antwort ausloest - wer den Wechsel sehen will, saehe ihn sonst
            // nie.
            mic: self.mikro_status(handle),
            rechner: self.rechner().as_ref().map(|r| r.status()),
            // Und die Zahlen des Haushalts. Sie haengen an keinem Audiogeraet - sie stehen
            // trotzdem hier, weil dieser Bericht der eine Ort ist, an dem die Oberflaeche
            // zehnmal je Sekunde nachsieht.
            wellen: {
                let bilanz = self.ressourcen.bilanz();
                crate::server::protocol::WellenStatus {
                    // Zählt alle Worker, einschließlich Quellenhaltung.
                    decodes: bilanz.worker_gestartet,
                    ressourcen_laeufe: bilanz.worker_cachebar_gestartet,
                    treffer: bilanz.cachetreffer,
                    in_flight: bilanz.laufende_publikationen as u64,
                    wartend: bilanz.offene_anfragen as u64,
                    cache_bytes: self.wellen_cache_bytes(),
                    // Der Broker fasst gleiche Auftraege immer zusammen: Zweite Verbraucher
                    // haengen sich an die laufende Publikation.
                    zusammengefasst: true,
                    // Die zwei Zahlen des Steuerpfads haben im Broker keine Entsprechung: Er weist
                    // keine Befehle ab, sondern haelt sie in seiner Warteschlange und begrenzt nach
                    // Speicher statt nach Stueckzahl. Sie bleiben auf 0, denn eine geratene Zahl waere
                    // schlimmer.
                    befehle_offen: 0,
                    befehle_abgewiesen: 0,
                    haushalt: Some(self.ressourcen.haushaltsdiagnose().into()),
                    performance_profile: Some(*crate::ressourcen::performance_profile::current()),
                }
            },
            ereignisse: ereignisse.map(Into::into),
            seq_positionen: ereignisse
                .into_iter()
                .flat_map(|s| s.positionen.into_iter().flatten())
                .map(|p| {
                    let mut punkt = crate::server::protocol::SeqPosition::from(p);
                    // Wer hier auf seine Eins wartet und wie lange noch, aus dem Planungsdienst.
                    punkt.wartend = handle
                        .wartende_ereignisplanung(punkt.adresse)
                        .and_then(|rest| self.seq_wartend(zeitlinienplatz(punkt.adresse)?, rest));
                    punkt
                })
                .collect(),
            // Die gewählte Stimme je Adresse und was jede Oberfläche zeigt. Leer, solange
            // niemand wählt und meldet.
            seq_stimmwahl: self.stimmwahl.bericht(),
            griffe: super::griffe::GriffBericht::aus(handle),
            // Leer, solange nichts läuft — dann fehlt das Feld auf der Leitung.
            exporte: self.exporte.stand(),
            marken_offen: self.marken_offen(),
            bibliothek_analyse: self.stapel_stand(),
        })
    }

    /// Die laufenden Exporte der Engine: Nummern, Abbruch, Ereignisse an alle Verbindungen.
    pub(super) fn exporte(&self) -> &super::ws::exporte::ExportRegister {
        &self.exporte
    }

    pub(super) fn seq_zeitlinien_abonnieren(
        &self,
    ) -> tokio::sync::watch::Receiver<[Option<Event>; SEQ_ADRESSEN]> {
        self.seq_zeitlinien.subscribe()
    }

    /// Nur echte Erfolgsevents verändern die Anzeige. Die direkte Antwort
    /// und alle fremden Sitzungen erhalten dieselbe Herkunft und Bindung.
    pub(super) fn melde_seq_zeitlinie(
        &self,
        ereignis: Event,
        sitzung: u32,
        name: Option<String>,
    ) -> Event {
        let Some(index) = platz_der_meldung(&ereignis) else {
            return ereignis;
        };
        let rest = self.rest_bis_zur_eins(index);
        let mut gemeldet = None;
        self.seq_zeitlinien.send_modify(|stand| {
            gemeldet = Some(self.trage_zeitlinie_ein(
                &mut stand[index],
                index,
                ereignis.clone(),
                sitzung,
                name.clone(),
                rest,
            ));
        });
        gemeldet.unwrap_or(ereignis)
    }

    /// Meldet den klingenden Plan mit neuem Inhalt, während der Auftrag `wartet` auf seine Eins wartet. Geprüft unter
    /// dem Watch-Schloss, unter dem auch die Grenze eingetragen wird. Eine Absage geht durch, ohne den Stand
    /// anzufassen.
    pub(super) fn melde_im_warten(
        &self,
        ereignis: Event,
        sitzung: u32,
        name: &str,
        wartet: u64,
    ) -> Option<Event> {
        let Some(index) = platz_der_meldung(&ereignis) else {
            return Some(ereignis);
        };
        let rest = self.rest_bis_zur_eins(index);
        let mut gemeldet = None;
        self.seq_zeitlinien.send_if_modified(|stand| {
            if !self.geraete_folger.steht_noch_aus(index, wartet) {
                return false;
            }
            gemeldet = Some(self.trage_zeitlinie_ein(
                &mut stand[index],
                index,
                ereignis,
                sitzung,
                Some(name.to_string()),
                rest,
            ));
            true
        });
        gemeldet
    }

    /// Trägt eine Meldung in den Stand ihrer Adresse ein und gibt sie zurück, wie sie an den Auftraggeber geht. Läuft unter
    /// dem Watch-Schloss.
    fn trage_zeitlinie_ein(
        &self,
        stand: &mut Option<Event>,
        index: usize,
        mut ereignis: Event,
        sitzung: u32,
        name: Option<String>,
        rest: Option<(u64, f64)>,
    ) -> Event {
        // Ein Auftrag, der wartet, ändert nichts an dem, was klingt: Gemeldet wird der Stand der Adresse, dazu, wer
        // wartet.
        let mut rest = rest;
        let mut name = name;
        if let Event::SeqZeitlinie {
            id,
            wartet: true,
            rest_takte,
            hinweise,
            stand: zaehler,
            ..
        } = &ereignis
            && let Some(mut klingend) = stand.clone()
        {
            if let Event::SeqZeitlinie {
                id: auftrag,
                hinweise: saetze,
                stand: gezaehlt,
                wartet,
                aktiv,
                ..
            } = &mut klingend
            {
                (*auftrag, *gezaehlt, *wartet) = (*id, *zaehler, *aktiv);
                saetze.clone_from(hinweise);
            }
            // Der Dienst hat ihn eben erst angenommen; sein Messwert steht vielleicht noch nicht im Stand.
            let kennung = self.geraete_folger.wartet(index).map(|(k, _)| k);
            rest = rest
                .filter(|(k, _)| Some(*k) == kennung)
                .or(kennung.zip(*rest_takte));
            name = None;
            ereignis = klingend;
        }
        // Eine Erfolgsmeldung gehört zu dem Stream, der sie bestätigt hat. Geprüft unter dem
        // Watch-Schloss, unter dem auch der Streamwechsel räumt; so kann keine alte Meldung nach dem Räumen
        // wieder `spielend` eintragen.
        let jetzt = self.seq_stream_epoche.load(Ordering::Acquire);
        #[cfg(test)]
        let jetzt = if crate::ressourcen::mutanten::aktiv("zeitlinie_ueberlebt_stream") {
            0
        } else {
            jetzt
        };
        if jetzt != 0
            && matches!(
                &ereignis,
                Event::SeqZeitlinie { aktiv: true, stream_epoche, .. } if *stream_epoche != jetzt
            )
        {
            zeitlinie_ausschalten(&mut ereignis, None);
        }
        if let Event::SeqZeitlinie {
            session_id,
            projekt,
            transport_revision,
            ..
        } = &mut ereignis
        {
            *session_id = Some(sitzung);
            *transport_revision = match &*stand {
                Some(Event::SeqZeitlinie {
                    transport_revision, ..
                }) => transport_revision.saturating_add(1),
                _ => 1,
            };
            *projekt = name.or_else(|| match &*stand {
                Some(Event::SeqZeitlinie { projekt, .. }) => projekt.clone(),
                _ => None,
            });
        }
        // `folgen` gehört der Bindung, nicht einer Antwort: Jede Meldung einer aktiven
        // Zeitlinie desselben Projekts trägt es, auch Start und nahtlose Planung.
        if let Event::SeqZeitlinie {
            projekt: Some(p),
            aktiv: true,
            folgen,
            ..
        } = &mut ereignis
        {
            *folgen = self.geraete_folger.folgt(index).as_deref() == Some(p.as_str());
        }
        if let Event::SeqZeitlinie {
            projekt: Some(p),
            aktiv: true,
            hinweise,
            ..
        } = &mut ereignis
        {
            for satz in self.geraete_folger.stille(index, p) {
                if !hinweise.contains(&satz) {
                    hinweise.push(satz);
                }
            }
        }
        let mut gespeichert = ereignis.clone();
        for (meldung, antwort) in [(&mut ereignis, true), (&mut gespeichert, false)] {
            if let Event::SeqZeitlinie {
                aktiv,
                wartend,
                wartet,
                rest_takte,
                ..
            } = meldung
            {
                *wartend = rest
                    .filter(|_| *aktiv)
                    .and_then(|rest| self.seq_wartend(index, rest));
                // Nur die Antwort auf den Auftrag selbst sagt „du wartest“.
                *wartet = *wartet && antwort && wartend.is_some();
                *rest_takte = wartend.as_ref().filter(|_| *wartet).map(|w| w.rest_takte);
            }
        }
        *stand = Some(gespeichert);
        ereignis
    }

    /// Wer an dieser Adresse beim Planungsdienst auf seine Eins wartet und wie viele Takte noch. Nimmt das
    /// Audioschloss, also nie unter dem Watch-Schloss.
    fn rest_bis_zur_eins(&self, index: usize) -> Option<(u64, f64)> {
        let adresse = ereignisadresse_am_platz(index);
        self.audio().as_ref()?.wartende_ereignisplanung(adresse)
    }

    /// Dieselbe Auskunft, wie sie auf der Leitung steht.
    fn seq_wartend(
        &self,
        index: usize,
        (kennung, rest): (u64, f64),
    ) -> Option<crate::server::protocol::SeqWartend> {
        let (wer, muster) = self.geraete_folger.wartend(index)?;
        (wer == kennung).then(|| crate::server::protocol::SeqWartend {
            muster,
            // Auf Tausendstel: 4,0000001 rundete eine Anzeige sonst auf fünf.
            rest_takte: (rest * 1000.0).round() / 1000.0,
        })
    }

    /// Der Planungsdienst ist einen wartenden Auftrag los.
    pub(super) fn wartender_zu_ende(&self, index: usize, kennung: u64, gehoert: bool) {
        let rest = self.rest_bis_zur_eins(index);
        let zaehler = self.audio().as_ref().and_then(AudioHandle::ereignisstand);
        let mut tempo = None;
        self.seq_zeitlinien.send_if_modified(|staende| {
            let stand = &mut staende[index];
            let strom = match &*stand {
                Some(Event::SeqZeitlinie {
                    aktiv: true,
                    spielend: true,
                    stream_epoche,
                    ..
                }) => Some(*stream_epoche),
                _ => None,
            };
            let danach =
                self.geraete_folger
                    .warten_zu_ende(index, kennung, gehoert, strom.is_some());
            let Some((name, danach)) = danach else {
                return self.streiche_wartenden(stand, index);
            };
            let mut ereignis = danach.ereignis;
            let Event::SeqZeitlinie {
                id,
                adresse,
                stream_epoche,
                zeitlinien_epoche: Some(epoche),
                revision,
                stand: gezaehlt,
                ..
            } = &mut ereignis
            else {
                return false;
            };
            if strom != Some(*stream_epoche) {
                return false;
            }
            *id = 0;
            if let Some(jetzt) = zaehler.filter(|z| z.stream_epoche == *stream_epoche) {
                *gezaehlt = jetzt.into();
            }
            tempo = super::ws::plantempo::Plantempo::von(
                &danach.quelle,
                self.seq_kontext.gespielt(*adresse).as_deref(),
                DeckId::neu(*adresse),
            );
            self.seq_kontext.plan(
                *adresse,
                *stream_epoche,
                *epoche,
                revision.clone(),
                danach.quelle,
            );
            self.trage_zeitlinie_ein(stand, index, ereignis, SITZUNG_ENGINE, Some(name), rest);
            true
        });
        if let Some(tempo) = tempo
            && let Some(audio) = self.audio().as_ref()
        {
            tempo.zieht_nach(self, audio, true);
        }
    }

    pub(super) fn niemand_wartet_mehr(&self, index: usize) {
        self.seq_zeitlinien
            .send_if_modified(|staende| self.streiche_wartenden(&mut staende[index], index));
    }

    /// Nimmt `wartend` aus einem Stand, wenn an der Adresse niemand mehr wartet. Ein neuerer Auftrag meldet sich selbst.
    fn streiche_wartenden(&self, stand: &mut Option<Event>, index: usize) -> bool {
        let Some(Event::SeqZeitlinie {
            id,
            session_id,
            transport_revision,
            wartend,
            ..
        }) = stand
        else {
            return false;
        };
        if wartend.is_none() || self.geraete_folger.wartet(index).is_some() {
            return false;
        }
        *wartend = None;
        *id = 0;
        *session_id = Some(SITZUNG_ENGINE);
        *transport_revision = transport_revision.saturating_add(1);
        true
    }

    /// Rückt die Revision der gebundenen Zeitlinie an `index` nach, wenn das Projekt `name` nur Werte geschrieben
    /// bekam. Nur eine Bindung, die genau auf einem `vorher` steht, rückt vor — Epochen, Muster, Plan und
    /// `spielend` bleiben, `transportRevision` steigt, Absender ist der Folger (0). Zurück kommt die Meldung, die
    /// an alle Sitzungen geht.
    pub(super) fn seq_revision_nachziehen(
        &self,
        index: usize,
        name: &str,
        schritte: &[(&str, &str)],
    ) -> Option<Event> {
        let rest = self.rest_bis_zur_eins(index);
        let mut gemeldet = None;
        self.seq_zeitlinien.send_if_modified(|stand| {
            let Some(Some(alt)) = stand.get(index) else {
                return false;
            };
            let Event::SeqZeitlinie {
                aktiv: true,
                projekt: Some(projekt),
                revision: Some(revision),
                ..
            } = alt
            else {
                return false;
            };
            if projekt != name {
                return false;
            }
            let mut ziel = revision.clone();
            for (vorher, nachher) in schritte {
                if ziel == *vorher {
                    ziel = (*nachher).to_string();
                }
            }
            if ziel == *revision {
                return false;
            }
            let mut neu = alt.clone();
            if let Event::SeqZeitlinie {
                id,
                session_id,
                revision,
                transport_revision,
                wartend,
                ..
            } = &mut neu
            {
                *id = 0;
                *session_id = Some(0);
                *revision = Some(ziel);
                *transport_revision = transport_revision.saturating_add(1);
                *wartend = rest.and_then(|rest| self.seq_wartend(index, rest));
            }
            stand[index] = Some(neu.clone());
            gemeldet = Some(neu);
            true
        });
        gemeldet
    }

    /// Endet die Engine, enden ihre Exporte: Bricht jeden laufenden Export ab — ohne Teil-Datei, wie bei jedem
    /// Abbruch — und sagt es allen Verbindungen (`exportAbgebrochen` mit Grund `engineEnde`).
    ///
    /// Eine Funktion für alle Auslöser des Schlusssignals: der Befehl `beenden` (`server/ws.rs`, vor seiner
    /// Antwort) und Strg+C und das Ende des Fensters (`main.rs`, nach dem `select!`). Ein zweiter Aufruf ändert
    /// nichts und quittiert nichts noch einmal.
    pub fn exporte_beenden(&self) -> usize {
        self.exporte
            .alle_abbrechen(super::ws::exporte::Abbruchgrund::EngineEnde)
    }

    pub fn uptime_ms(&self) -> u64 {
        // as u64 ist hier gefahrlos: der Wert müsste 584 Millionen Jahre
        // laufen, um zu überlaufen.
        self.started.elapsed().as_millis() as u64
    }

    /// Vergibt die nächste Sitzungsnummer.
    pub fn next_session_id(&self) -> u32 {
        self.next_session.fetch_add(1, Ordering::Relaxed)
    }

    /// Belegt einen von `grenze` Plätzen für eine WebSocket-Verbindung — `None`, wenn
    /// alle belegt sind. Zählen und Prüfen sind ein Schritt (`fetch_update`): Zwei
    /// gleichzeitige Verbindungen können den letzten Platz nicht beide bekommen.
    pub fn verbindung_belegen(&self, grenze: usize) -> Option<VerbindungsPlatz> {
        self.ws_verbindungen
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < grenze).then_some(n + 1)
            })
            .ok()?;
        Some(VerbindungsPlatz(Arc::clone(&self.ws_verbindungen)))
    }

    pub fn ws_verbindungen(&self) -> usize {
        self.ws_verbindungen.load(Ordering::Acquire)
    }

    /// Vergleicht ein übergebenes Token in konstanter Zeit mit dem echten.
    ///
    /// Ein `==` auf `String` bricht beim ersten abweichenden Byte ab und verrät
    /// darüber, wie viele Zeichen stimmten. Hier ist das kaum ausnutzbar, aber
    /// der richtige Vergleich kostet vier Zeilen.
    pub fn token_stimmt(&self, angeboten: &str) -> bool {
        let a = self.token.as_bytes();
        let b = angeboten.as_bytes();
        if a.len() != b.len() {
            return false;
        }
        let mut unterschied = 0u8;
        for (x, y) in a.iter().zip(b.iter()) {
            unterschied |= x ^ y;
        }
        unterschied == 0
    }
}

/// Der Steuerpfad des Abspielkopfs: der Renderer-Thread, der Plan, den er gerade
/// füllt, die dekodierten Quellen und die laufende Epoche.
///
/// Der Quellen-Cache hat als Deckel den Plan: `spiele_schnitt` behält beim nächsten
/// Plan nur, was der braucht.
#[derive(Debug)]
pub struct VerbindungsPlatz(Arc<AtomicUsize>);

impl Drop for VerbindungsPlatz {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[derive(Default)]
pub struct SchnittSteuerung {
    /// Nutzerreihenfolge länger vorbereiteter `schnittSpielen`-Aufträge.
    /// Das Feld liegt bewusst im selben Schloss wie `plan` und `quellen`.
    pub ladegeneration: u64,
    pub(crate) annahme: Option<crate::server::protocol::SchnittAnnahme>,
    pub(crate) pakete: u64,
    /// Quellgeneration des tatsächlich angenommenen Plans; neue Vorbereitung ändert sie nicht.
    pub(crate) plan_generation: u64,
    pub renderer: Option<crate::schnitt_renderer::Renderer>,
    pub plan: Option<Arc<crate::schnitt_renderer::Plan>>,
    /// Er liegt hier, damit `schnittWerte` nur die Spurwerte austauschen und
    /// neu bauen kann, ohne dass die Oberfläche jeden Clip noch einmal
    /// schickt und ohne dass jeder Pfad noch einmal durch `pfad_erlaubt`
    /// geht. Das ist keine zweite Wahrheit über Leserechte: Was hier
    /// steht, hat `schnitt_auftrag` bereits geprüft, und es wird nie um
    /// einen Pfad erweitert — `schnittWerte` fasst `clips` nicht an.
    ///
    /// Fällt der Plan (`schnittEntladen`, Gerätewechsel), fällt er mit.
    pub auftrag: Option<Arc<crate::schnitt::Auftrag>>,
    /// Die Quellen, die der laufende Plan liest — je (Pfad, Dehnung) eine.
    ///
    /// Faktor 1 hält nur eine `PcmQuelle`; ihre begrenzten Blöcke liegen im globalen
    /// Ressourcenbroker. Ein echter Warp hält den klangtreuen, begrenzten
    /// WSOLA-Vollpuffer als ausdrücklichen Übergangsweg.
    pub quellen: std::collections::HashMap<(PathBuf, u64), crate::schnitt_spieler::Quellbasis>,
    /// Zählt bei jedem Plan und jedem Sprung — der Spieler verwirft
    /// Blöcke älterer Epochen.
    pub epoche: u32,
    pub je_takt: f64,
    /// Tatsächliche musikalische TempoIndex-Uhr des angenommenen Plans.
    pub(crate) uhr: Option<Arc<crate::projekt::schnittuhr::SchnittUhr>>,
    pub frames: u64,
    /// Die Schleife in Frames, so wie Spieler und Renderer sie haben — der Bericht
    /// rechnet sie in Takte zurück.
    pub schleife: Option<(u64, u64)>,
    /// Ein Scrub ist selbst nichts als eine kurze Schleife, die dem Zeiger folgt. Die
    /// zwei Ebenen unterscheiden sich nur hier: Spieler und Renderer sehen bloss eine
    /// Schleife und müssen von Scrub nichts wissen.
    pub scrub_vorher: Option<Option<(u64, u64)>>,
    /// Wann `schnittSpurLive` zuletzt eine Epoche eingesetzt hat: höchstens eine je `LIVE_EPOCHE_ABSTAND` —
    /// dazwischen landen die Werte nur in der Live-Tafel, die der Renderer je Block liest.
    pub live_epoche_zuletzt: Option<std::time::Instant>,
    /// Ein Live-Wert wartet noch auf seine Epoche; die nächste Live-Nachricht nach dem Abstand oder `schnittBasisWerte`
    /// holt sie nach.
    pub live_epoche_offen: bool,
}

impl SchnittSteuerung {
    pub(crate) fn takt_an_frame(&self, frame: u64, rate: u32) -> Option<f64> {
        if rate == 0 {
            return None;
        }
        match &self.uhr {
            Some(uhr) => uhr.takt_an_sekunden(frame as f64 / f64::from(rate)).ok(),
            None if self.je_takt > 0.0 => Some(frame as f64 / self.je_takt),
            None => None,
        }
    }
}

/// Der Pegel jeder Spur mit Pegelfahrt an der Stelle `frame`: Istwert, Sollwert und Schreiber aus
/// `Pegelbahn::wirksam` — derselben Funktion, die Bounce und Abspielkopf rufen, nicht einer Kopie. Spuren ohne Fahrt
/// und eingefrorene Spuren (der Stem trägt die Fahrt) fehlen; ohne gültigen Takt gibt es nichts zu melden.
pub(crate) fn spuren_im_bericht(
    auftrag: &crate::schnitt::Auftrag,
    frame: u64,
    je_takt: f64,
) -> SchnittSpurStaende {
    if !(je_takt.is_finite() && je_takt > 0.0) {
        return SchnittSpurStaende::default();
    }
    let n = usize::try_from(frame).unwrap_or(usize::MAX);
    SchnittSpurStaende::aus(auftrag.spuren.iter().enumerate().filter_map(|(i, spur)| {
        let bahn = crate::schnitt::spurbahn(spur)?;
        let w = bahn.wirksam(n, je_takt);
        Some(SchnittSpurStand {
            spur: u16::try_from(i).unwrap_or(u16::MAX),
            wert: w.ist,
            soll: w.soll,
            schreiber: w.schreiber.wort(),
        })
    }))
}

#[derive(Debug, thiserror::Error)]
pub enum StateError {
    #[error("Zufallsquelle des Betriebssystems nicht verfügbar: {0}")]
    Zufall(String),
}

/// Der Ursprung eines `seqZeitlinie`-Stands, den keine Sitzung befohlen hat: Die Engine selbst schaltet
/// ihn aus, wenn der Stream wechselt. Sitzungsnummern beginnen bei 1 ([`AppState::next_session_id`]), die 0
/// gehört damit niemandem — jede verbundene Sitzung liest den Stand als fremd.
pub(crate) const SITZUNG_ENGINE: u32 = 0;

/// Die Streamepoche des Planungsdienstes an diesem Griff; `0` ohne Griff oder ohne Dienst.
fn stream_epoche_von(audio: Option<&AudioHandle>) -> u64 {
    audio
        .and_then(AudioHandle::ereignisstand)
        .map_or(0, |stand| stand.stream_epoche)
}

/// Der Platz einer Ereignisadresse in den Feldern je Adresse: 0 ist der globale Sequenzer, dahinter die Decks.
fn zeitlinienplatz(adresse: u8) -> Option<usize> {
    match adresse {
        255 => Some(0),
        a if usize::from(a) < MAX_KANAELE => Some(usize::from(a) + 1),
        _ => None,
    }
}

/// Die Ereignisadresse eines Platzes (Gegenstück zu [`zeitlinienplatz`]).
fn ereignisadresse_am_platz(index: usize) -> u8 {
    index
        .checked_sub(1)
        .and_then(|deck| u8::try_from(deck).ok())
        .unwrap_or(255)
}

/// Der Platz, dem eine Meldung gilt; `None`, wenn sie keine Zeitlinie ist.
fn platz_der_meldung(ereignis: &Event) -> Option<usize> {
    match ereignis {
        Event::SeqZeitlinie { adresse, .. } => zeitlinienplatz(*adresse),
        _ => None,
    }
}

/// Macht aus einem Zeitlinienstand, an dem noch ein Plan hing, den Stand „aus“ — dieselben Felder wie die Antwort
/// auf `seqZeitlinieStopp`. `false`, wenn dort nichts hing (dann bleibt der Eintrag, wie er ist).
///
/// `neuer_stand` sind die Zähler des Streams, der jetzt läuft; ohne ihn bleiben die alten stehen und sagen, was
/// für sie gilt: Ihr Dienst ist beendet.
fn zeitlinie_ausschalten(
    ereignis: &mut Event,
    neuer_stand: Option<&crate::server::protocol::EreignisStatus>,
) -> bool {
    let Event::SeqZeitlinie {
        aktiv,
        spielend,
        revision,
        muster,
        stream_epoche,
        zeitlinien_epoche,
        quelle,
        spuren,
        ereignisse,
        stand,
        wartend,
        ..
    } = ereignis
    else {
        return false;
    };
    if !*aktiv {
        return false;
    }
    *wartend = None;
    *aktiv = false;
    *spielend = false;
    *revision = None;
    *muster = None;
    *zeitlinien_epoche = None;
    *quelle = "aus";
    *spuren = 0;
    *ereignisse = 0;
    match neuer_stand {
        Some(neu) => {
            *stream_epoche = neu.stream_epoche;
            *stand = *neu;
        }
        None => stand.dienst_beendet = true,
    }
    true
}

/// Zieht ein Token aus der Zufallsquelle des Betriebssystems und kodiert es hexadezimal.
fn zufalls_token() -> Result<String, StateError> {
    let mut bytes = [0u8; TOKEN_BYTES];
    crate::zufall::fuelle(&mut bytes).map_err(|e| StateError::Zufall(e.to_string()))?;
    let mut s = String::with_capacity(TOKEN_BYTES * 2);
    for b in bytes {
        use std::fmt::Write as _;
        // schreibt in einen String, kann nicht fehlschlagen
        let _ = write!(s, "{b:02x}");
    }
    Ok(s)
}

/// Ein vollstaendiger Zustandsbericht an die Oberflaeche.
pub struct Bericht {
    pub bibliothek_analyse: crate::server::protocol::BibliothekAnalyseStand,
    pub audio: AudioStatus,
    pub decks: [DeckStatus; MAX_KANAELE],
    /// Wieviele der Kanaele gerade laufen. Kuerzt `decks` auf der Leitung.
    pub aktive_kanaele: usize,
    pub sequenzer: SequenzerStatus,
    pub master: Pegel,
    /// Der Effekt-Slot am Master.
    pub effekt: crate::server::protocol::EffektBericht,
    /// Der Kopfhörerweg.
    pub cue: crate::server::protocol::CueStatus,
    /// Der Booth-Weg - nur seine zwei Driftzaehler.
    pub booth: crate::server::protocol::BoothStatus,
    /// Der Mikrofon-Eingang - Geraet, Pegel, Latenz, Zaehler.
    pub mic: crate::server::protocol::MikroStatus,
    /// Nur, solange aufgenommen wird, was andere Programme spielen.
    pub rechner: Option<crate::server::protocol::RechnerStatus>,
    /// Nur, solange eine Fläche im Abspielkopf liegt.
    pub schnitt: Option<SchnittStatus>,
    /// Der Haushalt fuer schwere Arbeit - vier Zaehler, eine Byte-Zahl und ein
    /// Schalter, der fest `true` ist.
    pub wellen: crate::server::protocol::WellenStatus,
    /// `None`, solange keine Ausgabe laeuft - dann gibt es auch keinen Planungsthread.
    pub ereignisse: Option<crate::server::protocol::EreignisStatus>,
    pub seq_positionen: Vec<crate::server::protocol::SeqPosition>,
    /// Die gewählte Stimme je Sequenzeradresse.
    pub seq_stimmwahl: crate::server::stimmwahl::StimmwahlBericht,
    /// Die gehaltenen Griffe je Ort.
    pub griffe: super::griffe::GriffBericht,
    /// Die laufenden Exporte. Leer, solange keiner läuft.
    pub exporte: Vec<crate::server::protocol::ExportStatus>,
    /// Warum gesetzte Marken noch nicht auf der Platte sind.
    pub marken_offen: Option<String>,
}

impl Bericht {
    /// Verpackt den Bericht als Ereignis fuer die Leitung.
    pub fn zu_ereignis(self) -> Event {
        Event::Status {
            bibliothek_analyse: self.bibliothek_analyse,
            audio: self.audio,
            // Nur die aktiven Kanaele gehen ueber die Leitung.
            decks: self
                .decks
                .into_iter()
                .take(self.aktive_kanaele.clamp(1, MAX_KANAELE))
                .collect(),
            sequenzer: self.sequenzer,
            seq_aufnahme: None,
            effekt: self.effekt,
            master: self.master,
            cue: self.cue,
            booth: self.booth,
            mic: self.mic,
            rechner: self.rechner,
            schnitt: self.schnitt,
            wellen: self.wellen,
            ereignisse: self.ereignisse,
            seq_positionen: self.seq_positionen,
            seq_stimmwahl: self.seq_stimmwahl,
            griffe: self.griffe,
            exporte: self.exporte,
            marken_offen: self.marken_offen,
        }
    }
}

/// Das klingende Tempo eines Beatgrids: Schläge je Minute mal Tempofaktor.
///
/// Eigene Funktion und nicht drei Zeilen in [`AppState::echo_zeitbasis`], weil sie
/// sonst nur mit laufender Ausgabe prüfbar wäre — den Tempofaktor liefert die
/// Telemetrie, und die gibt es im Test nicht.
fn klingendes_grid_tempo(intervall_s: f64, pitch: f64) -> Option<f64> {
    if !intervall_s.is_finite() || intervall_s <= 0.0 {
        return None;
    }
    let bpm = 60.0 / intervall_s * pitch;
    (bpm.is_finite() && bpm > 0.0).then_some(bpm)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::protocol::Aufnahmequelle;

    fn zeitlinien_quittung(adresse: u8, spielend: bool) -> Event {
        Event::SeqZeitlinie {
            id: 7,
            transport_revision: 0,
            session_id: None,
            projekt: None,
            revision: spielend.then(|| "dateistand".into()),
            muster: spielend.then(|| "muster:1".into()),
            stream_epoche: 1,
            zeitlinien_epoche: spielend.then_some(9),
            aktiv: spielend,
            spielend,
            adresse,
            quelle: "globalSequencer",
            spuren: 2,
            ereignisse: 8,
            stand: crate::server::protocol::EreignisStatus {
                stream_epoche: 1,
                geraeteframe: 0,
                plan_unterlaeufe: 0,
                spaete_ereignisse: 0,
                rueckgabe_parkierungen: 0,
                planungsfehler: 0,
                vorgefuellte_pakete: 3,
                dienst_beendet: false,
            },
            folgen: false,
            hinweise: Vec::new(),
            wartend: None,
            wartet: false,
            rest_takte: None,
        }
    }

    #[test]
    fn zeitlinienstand_erreicht_zwei_sitzungen_und_spaeten_abonnenten() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let mut a = state.seq_zeitlinien_abonnieren();
        let mut b = state.seq_zeitlinien_abonnieren();
        assert!(a.borrow_and_update().iter().all(Option::is_none));
        assert!(b.borrow_and_update().iter().all(Option::is_none));
        let antwort =
            state.melde_seq_zeitlinie(zeitlinien_quittung(255, true), 42, Some("Bass".into()));
        assert!(a.has_changed().unwrap());
        assert!(b.has_changed().unwrap());
        for empfaenger in [&mut a, &mut b] {
            let stand = empfaenger.borrow_and_update();
            assert_eq!(
                serde_json::to_value(&stand[0]).unwrap(),
                serde_json::to_value(&antwort).unwrap()
            );
        }
        let spaet = state.seq_zeitlinien_abonnieren();
        assert!(matches!(&spaet.borrow()[0], Some(Event::SeqZeitlinie {
            session_id: Some(42), projekt: Some(name), spielend: true,
            revision: Some(revision), muster: Some(muster),
            stream_epoche: 1, zeitlinien_epoche: Some(9), ..
        }) if name == "Bass" && revision == "dateistand" && muster == "muster:1"));
    }

    /// Kontrollen: ein anderes Projekt, und der nächste Klang mit allen Dateien.
    #[test]
    fn die_stille_spur_steht_in_jeder_meldung_bis_zum_naechsten_klang() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let satz = "Spur 3: „Clap“ bleibt still. Die Datei „clap.wav“ fehlt.".to_string();
        let saetze = |e: &Event| match e {
            Event::SeqZeitlinie { hinweise, .. } => hinweise.clone(),
            _ => panic!("keine Zeitlinie: {e:?}"),
        };
        let melde = |projekt: &str| {
            let antwort = state.melde_seq_zeitlinie(
                zeitlinien_quittung(255, true),
                42,
                Some(projekt.to_string()),
            );
            let stand = state.seq_zeitlinien_abonnieren().borrow()[0].clone();
            assert_eq!(saetze(&antwort), saetze(&stand.expect("der Stand steht")));
            saetze(&antwort)
        };
        assert!(melde("Bass").is_empty());
        state
            .geraete_folger
            .merke_herkunft(0, Some(("Bass".into(), 1)));
        state.geraete_folger.merke_stille(0, vec![satz.clone()]);
        assert_eq!(melde("Bass"), vec![satz.clone()]);
        assert_eq!(melde("Bass"), vec![satz], "auch die zweite, nur einmal");
        assert!(melde("Anderes").is_empty(), "sein Klang ist es nicht");
        state.geraete_folger.merke_stille(0, Vec::new());
        assert!(melde("Bass").is_empty(), "die Datei ist wieder da");
    }

    #[test]
    fn zeitlinienstand_trennt_adressen_und_behaelt_projekt_beim_stop() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let mut empfaenger = state.seq_zeitlinien_abonnieren();
        state.melde_seq_zeitlinie(zeitlinien_quittung(255, true), 1, Some("Global".into()));
        state.melde_seq_zeitlinie(zeitlinien_quittung(1, true), 2, Some("Deck B".into()));
        state.melde_seq_zeitlinie(zeitlinien_quittung(255, false), 3, None);
        let stand = empfaenger.borrow_and_update();
        assert!(matches!(&stand[0], Some(Event::SeqZeitlinie {
            session_id: Some(3), projekt: Some(name), spielend: false, transport_revision: 2,
            revision: None, muster: None, stream_epoche: 1, zeitlinien_epoche: None, ..
        }) if name == "Global"));
        assert!(stand[1].is_none());
        assert!(matches!(&stand[2], Some(Event::SeqZeitlinie {
            session_id: Some(2), projekt: Some(name), adresse: 1, spielend: true, transport_revision: 1, ..
        }) if name == "Deck B"));
    }

    #[test]
    fn zeitlinien_absage_und_ungueltige_adresse_veraendern_keinen_stand() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let mut empfaenger = state.seq_zeitlinien_abonnieren();
        empfaenger.borrow_and_update();
        state.melde_seq_zeitlinie(
            Event::Error {
                id: Some(7),
                code: crate::server::protocol::ErrorCode::BadRequest,
                message: "Abgelehnt".into(),
            },
            4,
            Some("Fehler".into()),
        );
        state.melde_seq_zeitlinie(zeitlinien_quittung(16, true), 4, Some("Falsch".into()));
        assert!(!empfaenger.has_changed().unwrap());
        assert!(empfaenger.borrow().iter().all(Option::is_none));
    }

    /// Ein neuer Stream trägt keine Zeitlinie — und der Speicher sagt es. Global und Deck B spielen, Deck C
    /// ist schon gestoppt; dann wechselt das Ausgabegerät.
    ///
    /// Rot mit `HADES_MUTANT=zeitlinie_ueberlebt_stream`.
    #[test]
    fn ein_neuer_stream_schaltet_haengende_zeitlinien_aus_und_sagt_es_allen() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.melde_seq_zeitlinie(zeitlinien_quittung(255, true), 42, Some("Bass".into()));
        state.melde_seq_zeitlinie(zeitlinien_quittung(1, true), 7, Some("Deck B".into()));
        state.melde_seq_zeitlinie(zeitlinien_quittung(2, false), 7, None);
        let gestoppt =
            serde_json::to_value(&state.seq_zeitlinien_abonnieren().borrow()[3]).unwrap();
        // Der Vergleich weiter unten bestünde auch zwischen zwei `null`: Erst hier steht fest, dass es den Stand gibt.
        assert_eq!(gestoppt["aktiv"], false, "{gestoppt}");
        assert_eq!(gestoppt["adresse"], 2, "{gestoppt}");
        let mut verbunden = state.seq_zeitlinien_abonnieren();
        verbunden.borrow_and_update();

        let (neu, _ring) = AudioHandle::fuer_test(64);
        drop(state.tausche_audio(neu));

        assert!(
            verbunden.has_changed().unwrap(),
            "schon verbundene Sitzungen erfahren, dass ihre Zeitlinie weg ist"
        );
        // Eine Oberfläche, die sich erst jetzt verbindet, bekommt diesen Stand nach `hello`.
        let spaet = state.seq_zeitlinien_abonnieren();
        let stand = spaet.borrow();
        for (index, adresse, name) in [(0, 255, "Bass"), (2, 1, "Deck B")] {
            assert!(
                matches!(&stand[index], Some(Event::SeqZeitlinie {
                    id: 0, session_id: Some(SITZUNG_ENGINE), projekt: Some(projekt),
                    aktiv: false, spielend: false, transport_revision: 2,
                    revision: None, muster: None, zeitlinien_epoche: None,
                    quelle: "aus", spuren: 0, ereignisse: 0, adresse: a, ..
                }) if projekt == name && *a == adresse),
                "Adresse {adresse}: {}",
                serde_json::to_string(&stand[index]).unwrap()
            );
        }
        assert_eq!(
            serde_json::to_value(&stand[3]).unwrap(),
            gestoppt,
            "ein Stand, der schon aus war, bleibt, wie er ist"
        );
        drop(stand);

        // Kontrolle: Jetzt hängt nirgends mehr eine Zeitlinie — ein weiterer Wechsel ändert nichts.
        let mut ruhig = state.seq_zeitlinien_abonnieren();
        ruhig.borrow_and_update();
        let (noch_einer, _ring2) = AudioHandle::fuer_test(64);
        drop(state.tausche_audio(noch_einer));
        assert!(!ruhig.has_changed().unwrap());
    }

    /// Das Rennen dazu: Eine Aktivierung gelingt noch am alten Stream, ihre Meldung trifft aber erst nach dem
    /// Gerätewechsel ein. Sie darf `spielend` nicht wieder eintragen — die Antwort an ihre Sitzung und der Stand
    /// für alle sagen „aus“. Kontrolle: Dieselbe Meldung mit der Epoche des laufenden Streams bleibt, was sie
    /// ist.
    #[test]
    fn eine_erfolgsmeldung_des_ersetzten_streams_traegt_kein_spielend_mehr_ein() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let (griff, _ring, _planung) = AudioHandle::fuer_test_mit_planung(64);
        let laufend = griff.ereignisstand().unwrap().stream_epoche;
        assert_ne!(laufend, 0, "ein laufender Dienst hat eine Epoche");
        drop(state.tausche_audio(griff));
        let meldung = |epoche: u64| {
            let mut quittung = zeitlinien_quittung(255, true);
            if let Event::SeqZeitlinie { stream_epoche, .. } = &mut quittung {
                *stream_epoche = epoche;
            }
            quittung
        };

        let veraltet = state.melde_seq_zeitlinie(meldung(laufend + 1_000), 9, Some("Alt".into()));
        assert!(matches!(
            &veraltet,
            Event::SeqZeitlinie {
                session_id: Some(9),
                aktiv: false,
                spielend: false,
                zeitlinien_epoche: None,
                quelle: "aus",
                ..
            }
        ));
        assert!(matches!(
            &state.seq_zeitlinien_abonnieren().borrow()[0],
            Some(Event::SeqZeitlinie {
                spielend: false,
                aktiv: false,
                ..
            })
        ));

        let gueltig = state.melde_seq_zeitlinie(meldung(laufend), 9, Some("Neu".into()));
        assert!(matches!(
            &gueltig,
            Event::SeqZeitlinie { aktiv: true, spielend: true, stream_epoche, .. } if *stream_epoche == laufend
        ));
    }

    /// Das Rennen in der anderen Richtung: Der neue Griff ist veröffentlicht, das Räumen steht noch aus — und in
    /// diese Lücke fällt die Meldung einer Aktivierung, die schon am neuen Stream gelungen ist. Sie hängt an
    /// keinem ersetzten Stream: Das Räumen lässt sie stehen, mit Ursprung, Projekt und `transportRevision` ihrer
    /// Sitzung. Ohne den Blick auf die Epoche hiesse es „aus“, während die Zeitlinie klingt.
    #[test]
    fn das_raeumen_laesst_eine_zeitlinie_des_neuen_streams_stehen() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let (neu, _ring, _planung) = AudioHandle::fuer_test_mit_planung(64);
        let laufend = neu.ereignisstand().unwrap().stream_epoche;
        assert_ne!(laufend, 0, "ein laufender Dienst hat eine Epoche");
        let meldung = |adresse: u8, epoche: u64| {
            let mut quittung = zeitlinien_quittung(adresse, true);
            if let Event::SeqZeitlinie { stream_epoche, .. } = &mut quittung {
                *stream_epoche = epoche;
            }
            quittung
        };
        // Noch ohne Griff hält der Speicher keine Meldung gegen eine Epoche: So liegt die des neuen Streams schon
        // da, bevor geräumt wird — die Lücke zwischen Veröffentlichen und Räumen, ohne auf einen Thread zu warten.
        state.melde_seq_zeitlinie(meldung(255, laufend), 5, Some("Neu".into()));
        state.melde_seq_zeitlinie(meldung(1, laufend + 1_000), 6, Some("Alt".into()));

        drop(state.tausche_audio(neu));

        let spaet = state.seq_zeitlinien_abonnieren();
        let stand = spaet.borrow();
        assert!(
            matches!(&stand[0], Some(Event::SeqZeitlinie {
                id: 7, session_id: Some(5), projekt: Some(projekt),
                aktiv: true, spielend: true, transport_revision: 1,
                zeitlinien_epoche: Some(9), stream_epoche, ..
            }) if projekt == "Neu" && *stream_epoche == laufend),
            "die Zeitlinie des neuen Streams: {}",
            serde_json::to_string(&stand[0]).unwrap()
        );
        assert!(
            matches!(&stand[2], Some(Event::SeqZeitlinie {
                id: 0, session_id: Some(SITZUNG_ENGINE), projekt: Some(projekt),
                aktiv: false, spielend: false, transport_revision: 2,
                zeitlinien_epoche: None, quelle: "aus", stream_epoche, ..
            }) if projekt == "Alt" && *stream_epoche == laufend),
            "die Zeitlinie des ersetzten Streams: {}",
            serde_json::to_string(&stand[2]).unwrap()
        );
    }

    /// Eine Absage hinter der Installation: Der Planungsdienst hat für das Klangladen schon die Zeitlinie 10
    /// installiert. Der Stand der Adresse wird „aus“ und geht an alle, mit Ursprung Engine und gebundenem Projekt.
    ///
    /// Kontrollen im selben Lauf, jede würde den Stand sonst fälschlich ausschalten: ein anderer Stream, eine
    /// Epoche, die nicht jünger ist als die des Stands (dann gehört er einem Auftrag, der danach gelungen ist),
    /// eine ungültige Adresse — und die Zeitlinie auf Deck B bleibt, was sie ist.
    #[test]
    fn eine_absage_hinter_der_installation_schaltet_nur_die_ersetzte_zeitlinie_aus() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.melde_seq_zeitlinie(zeitlinien_quittung(255, true), 42, Some("Bass".into()));
        state.melde_seq_zeitlinie(zeitlinien_quittung(1, true), 7, Some("Deck B".into()));
        let mut verbunden = state.seq_zeitlinien_abonnieren();
        verbunden.borrow_and_update();

        state.seq_zeitlinie_nach_absage(255, 2, 10, None);
        state.seq_zeitlinie_nach_absage(255, 1, 9, None);
        state.seq_zeitlinie_nach_absage(16, 1, 10, None);
        assert!(
            !verbunden.has_changed().unwrap(),
            "fremder Stream, nicht jüngere Epoche, ungültige Adresse: nichts geht über die Leitung"
        );

        state.seq_zeitlinie_nach_absage(255, 1, 10, None);
        assert!(
            verbunden.has_changed().unwrap(),
            "schon verbundene Sitzungen erfahren, dass ihre Zeitlinie nicht mehr klingt"
        );
        let stand = verbunden.borrow_and_update();
        assert!(
            matches!(&stand[0], Some(Event::SeqZeitlinie {
                id: 0, session_id: Some(SITZUNG_ENGINE), projekt: Some(projekt),
                aktiv: false, spielend: false, transport_revision: 2,
                revision: None, muster: None, zeitlinien_epoche: None,
                quelle: "aus", spuren: 0, ereignisse: 0, adresse: 255, ..
            }) if projekt == "Bass"),
            "die ersetzte Zeitlinie: {}",
            serde_json::to_string(&stand[0]).unwrap()
        );
        assert!(
            matches!(&stand[2], Some(Event::SeqZeitlinie {
                session_id: Some(7), projekt: Some(projekt), aktiv: true, spielend: true,
                transport_revision: 1, zeitlinien_epoche: Some(9), ..
            }) if projekt == "Deck B"),
            "Deck B hat mit der Absage nichts zu tun: {}",
            serde_json::to_string(&stand[2]).unwrap()
        );
    }

    /// Spur 0 hat Fahrt und Hand (0,6 von Takt 0,5 bis 1,0), Spur 1 keine Fahrt, Spur 2 eine Fahrt, ist aber eingefroren.
    /// Rot, wo die Zuordnung fehlt (eine Spur ohne Fahrt oder eine eingefrorene im Bericht, ein falscher Schreiber);
    /// Kontrollfall: außerhalb der Strecke die Fahrt, Soll gleich Ist.
    #[test]
    fn der_bericht_nennt_den_schreiber_und_den_wirksamen_wert_je_spur_mit_fahrt() {
        use crate::projekt::automation::Kurve;
        use crate::schnitt::{Auftrag, BahnPunkt, PegelHand, Pegelbahn, Spur};
        let fahrt = || {
            Pegelbahn::neu([
                BahnPunkt {
                    takt: 0.0,
                    wert: 1.0,
                    kurve: Kurve::Linear,
                },
                BahnPunkt {
                    takt: 2.0,
                    wert: 0.25,
                    kurve: Kurve::Linear,
                },
            ])
            .expect("eine Fahrt")
        };
        let auftrag = Auftrag {
            tempo: 240.0,
            abtastrate: 48_000,
            clips: Vec::new(),
            spuren: vec![
                Spur {
                    pegelbahn: fahrt()
                        .mit_hand(PegelHand::neu(0.6, 0.5, Some(1.0)).expect("Strecke")),
                    ..Spur::default()
                },
                Spur::default(),
                Spur {
                    eingefroren: true,
                    pegelbahn: fahrt(),
                    ..Spur::default()
                },
            ],
            master_db: 0.0,
        };
        let je = 48_000.0; // 240 bpm: ein Takt ist eine Sekunde
        let liste = |frame: u64| -> Vec<SchnittSpurStand> {
            spuren_im_bericht(&auftrag, frame, je)
                .spuren()
                .copied()
                .collect()
        };
        // Takt 0,25, vor der Strecke: nur Spur 0 steht da, die Fahrt schreibt, Soll gleich Ist (1 − 0,75 · 0,125).
        let vor = liste(12_000);
        assert_eq!(
            vor.len(),
            1,
            "Spur 1 hat keine Fahrt, Spur 2 ist eingefroren: {vor:?}"
        );
        assert_eq!((vor[0].spur, vor[0].schreiber), (0, "fahrt"));
        assert!(
            (vor[0].wert - 0.906_25).abs() < 1e-6 && vor[0].wert.to_bits() == vor[0].soll.to_bits()
        );
        // Takt 0,75, in der Strecke: die Hand schreibt, der Istwert ist ihr Wert (hinter der Rampe).
        let mitten = liste(36_000);
        assert_eq!((mitten[0].spur, mitten[0].schreiber), (0, "hand"));
        assert!((mitten[0].wert - 0.6).abs() < 1e-6 && (mitten[0].soll - 0.6).abs() < 1e-6);
        // Takt 1,5, hinter der Strecke und hinter der Rückkehr: wieder die Fahrt (1 − 0,75 · 0,75).
        let hinten = liste(72_000);
        assert_eq!(hinten[0].schreiber, "fahrt");
        assert!((hinten[0].wert - 0.437_5).abs() < 1e-6, "{hinten:?}");
        // Ohne gültigen Takt gibt es nichts zu melden.
        assert!(spuren_im_bericht(&auftrag, 12_000, 0.0).ist_leer());
    }

    #[test]
    fn clip_absichten_zaehlen_je_stimme_getrennt() {
        let spiegel = SeqSpiegel::neu();
        let kick = crate::audio::Stimme::Kick;
        let snare = crate::audio::Stimme::Snare;
        let eins = spiegel.neue_seq_clip_generation(kick);
        let zwei = spiegel.neue_seq_clip_generation(kick);
        assert!(zwei > eins);
        assert_eq!(spiegel.seq_clip_generation(kick), zwei);
        assert_eq!(spiegel.seq_clip_generation(snare), 0);
    }

    /// Ein gezogener Pitch verschiebt das Echo — ein Beatgrid allein nicht.
    #[test]
    fn das_grid_tempo_zieht_mit_dem_pitch_mit() {
        // 124 BPM sind 0,483870… s je Schlag.
        let intervall = 60.0 / 124.0;
        let ruhend = klingendes_grid_tempo(intervall, 1.0).expect("124 BPM sind brauchbar");
        assert!((ruhend - 124.0).abs() < 1e-9, "124, nicht {ruhend}");

        let schnell = klingendes_grid_tempo(intervall, 1.08).expect("+8 % sind brauchbar");
        assert!(
            (schnell - 133.92).abs() < 1e-9,
            "124 mal 1,08 sind 133,92, nicht {schnell}"
        );
        // Und die Zeit selbst wird dabei kuerzer, nicht laenger — die Probe
        // am laufenden Deck misst genau diese Richtung nach.
        let langsam = klingendes_grid_tempo(intervall, 0.92).expect("-8 % sind brauchbar");
        assert!(langsam < ruhend && ruhend < schnell, "monoton im Pitch");
    }

    /// Unsinn gibt `None` statt einer Zahl ohne Bezugsrahmen.
    #[test]
    fn ein_unbrauchbares_grid_gibt_keine_zahl() {
        for (intervall, pitch) in [
            (0.0, 1.0),
            (-0.5, 1.0),
            (f64::NAN, 1.0),
            (f64::INFINITY, 1.0),
            (0.5, 0.0),
            (0.5, -1.0),
            (0.5, f64::NAN),
        ] {
            assert!(
                klingendes_grid_tempo(intervall, pitch).is_none(),
                "Intervall {intervall}, Pitch {pitch} darf keine Zahl geben"
            );
        }
        // Kontrolle: Der gute Fall daneben kommt durch — sonst prüfte die
        // Schleife nur, dass die Funktion immer `None` sagt.
        assert!(klingendes_grid_tempo(0.5, 1.0).is_some());
    }

    /// Das Bibliotheks-Schloss ist frei, während geschrieben wird.
    ///
    /// Gezählt wird, wie lange ein zweiter Thread auf das Bibliotheks-Schloss wartet —
    /// er misst seine Wartezeit selbst, sonst stünde im Ergebnis der Schlaf des Haupt-
    /// threads.
    ///
    /// Die Kontrolle steht daneben: derselbe Ablauf mit dem Schreiben innerhalb
    /// des Schlosses muss den zweiten Thread aufhalten.
    #[test]
    fn speichern_gibt_das_bibliotheks_schloss_frei() {
        use std::sync::mpsc;
        use std::time::Duration;

        /// Ob der Leser das Bibliotheks-Schloss bekommt, während der Schreiber schreibt.
        ///
        /// `verspaetung` verzögert den Start des Lesers künstlich: Die Antwort darf sich dadurch nicht ändern.
        fn leser_kommt_durch(im_schloss: bool, verspaetung: Duration) -> bool {
            let bibliothek = Arc::new(Mutex::new(crate::bibliothek::Bibliothek::default()));
            let schreiber_schloss = Arc::new(Mutex::new(()));
            let (fertig_tx, fertig_rx) = mpsc::channel::<()>();
            let (schreibt_tx, schreibt_rx) = mpsc::channel::<()>();

            let b_schreiber = Arc::clone(&bibliothek);
            let s_schreiber = Arc::clone(&schreiber_schloss);
            let schreiber = std::thread::spawn(move || {
                if im_schloss {
                    let halter = b_schreiber.lock().unwrap();
                    let text = crate::bibliothek::als_text(&halter).unwrap();
                    assert!(!text.1.is_empty(), "es muss etwas zu schreiben geben");
                    schreibt_tx.send(()).unwrap();
                    let _ = fertig_rx.recv();
                    drop(halter);
                } else {
                    // Das Schreiberschloss ordnet bereits die Aufnahme des Stands. Das
                    // Bibliotheks-Schloss bleibt trotzdem nur waehrend der Serialisierung gehalten.
                    let _ordnung = s_schreiber.lock().unwrap();
                    let text = {
                        let halter = b_schreiber.lock().unwrap();
                        crate::bibliothek::als_text(&halter).unwrap()
                    };
                    assert!(!text.1.is_empty(), "es muss etwas zu schreiben geben");
                    schreibt_tx.send(()).unwrap();
                    let _ = fertig_rx.recv();
                }
            });

            // Erst messen, wenn wirklich geschrieben wird.
            schreibt_rx.recv().unwrap();
            let (versucht_tx, versucht_rx) = mpsc::channel::<()>();
            let (gesperrt_tx, gesperrt_rx) = mpsc::channel::<()>();
            let b_leser = Arc::clone(&bibliothek);
            let leser = std::thread::spawn(move || {
                std::thread::sleep(verspaetung);
                // Der Leser sagt, dass er jetzt nach dem Schloss greift — ab hier läuft die Zeit.
                versucht_tx.send(()).unwrap();
                // `drop(..)` und nicht `let _ =`: clippy besteht darauf, weil
                // ein `let _` den Waechter sofort fallen liesse und das nach
                // einem Versehen aussieht. Genau das ist hier gewollt - der
                // Leser will nur wissen, OB er drankommt.
                drop(b_leser.lock().unwrap());
                let _ = gesperrt_tx.send(());
            });
            versucht_rx.recv().unwrap();
            let frist = if im_schloss {
                Duration::from_millis(150)
            } else {
                Duration::from_secs(5)
            };
            let kam_durch = gesperrt_rx.recv_timeout(frist).is_ok();
            fertig_tx.send(()).unwrap();
            leser.join().unwrap();
            schreiber.join().unwrap();
            kam_durch
        }

        // Die Verspätung des Lesers ändert die Antwort nicht — in beiden Richtungen.
        for verspaetung in [Duration::ZERO, Duration::from_millis(200)] {
            assert!(
                leser_kommt_durch(false, verspaetung),
                "der Leser muss durch, solange geschrieben wird (Verspätung {verspaetung:?})"
            );
            assert!(
                !leser_kommt_durch(true, verspaetung),
                "Kontrolle: unter EINEM Schloss muss der Leser warten (Verspätung {verspaetung:?}) - \
                 ohne diesen Nachweis misst der Test darueber nichts"
            );
        }
    }

    #[test]
    fn ein_hotcue_wartet_nicht_auf_den_schreiber() {
        use std::time::Duration;

        let ordner = crate::testordner::Testordner::neu("bib-nebenher");
        let datei = ordner.join("bibliothek.json");
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.mit_bibliothek(|b| *b = crate::bibliothek::lade_aus(datei.clone()));

        let ordnung = state.bib_schreiber.lock().unwrap();
        for n in 1..=3 {
            state.mit_bibliothek(|b| {
                b.eintraege.push(crate::bibliothek::Eintrag {
                    pfad: format!("C:/musik/{n}.wav"),
                    ..Default::default()
                });
            });
            state.speichere_bibliothek_nebenher();
        }
        assert!(
            !datei.exists(),
            "der Griff ist zurück, geschrieben ist noch nichts"
        );
        drop(ordnung);
        let frist = Instant::now() + Duration::from_secs(10);
        while !datei.exists() && Instant::now() < frist {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(crate::bibliothek::lade_aus(datei).eintraege.len(), 3);
        state.bibliothek_zu_ende();
        assert!(!state.bib_wartet.load(Ordering::Acquire));

        let ordnung = state.bib_schreiber.lock().unwrap();
        let wartender = {
            let state = Arc::clone(&state);
            std::thread::spawn(move || state.speichere_bibliothek())
        };
        std::thread::sleep(Duration::from_millis(50));
        assert!(!wartender.is_finished(), "der gewöhnliche Weg wartet");
        drop(ordnung);
        wartender.join().unwrap().unwrap();
    }

    /// Scheitert das Schreiben eines Hotcues, steht der Grund sofort im Bericht, es wird von selbst wieder versucht, und
    /// der Satz geht erst, wenn die Marke wirklich auf der Platte ist.
    #[test]
    fn ein_nicht_gespeicherter_hotcue_meldet_sich_und_wird_nachgeholt() {
        use std::time::Duration;

        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.bib_wartet.store(true, Ordering::Release);
        let mut gesehen = Vec::new();
        schreibe_marken(
            &state.bibliothek,
            &state.bib_schreiber,
            &state.bib_wartet,
            &state.bib_offen,
            |_, _| {
                gesehen.push(state.marken_offen());
                if gesehen.len() < 3 {
                    Err("Datei gesperrt".into())
                } else {
                    Ok(())
                }
            },
            |_| Duration::ZERO,
        );
        assert_eq!(gesehen.len(), 3, "zwei Fehlschläge, dann geschrieben");
        assert_eq!(gesehen[0], None);
        assert!(
            gesehen[1]
                .as_ref()
                .is_some_and(|s| s.contains("Datei gesperrt"))
        );
        assert_eq!(state.marken_offen(), None, "der Satz geht mit dem Erfolg");
        assert!(!state.bib_wartet.load(Ordering::Acquire));

        // Scheitert ein anderer Schreiber dazwischen, bleiben die Marken offen: Das Programmende holt sie nach.
        state.bib_wartet.store(true, Ordering::Release);
        assert!(
            state
                .speichere_bibliothek_mit(|_, _| Err("voll".into()))
                .is_err()
        );
        assert!(state.bib_wartet.load(Ordering::Acquire));
        // Und ein gewöhnlicher Erfolg nimmt sie mit.
        assert!(state.speichere_bibliothek_mit(|_, _| Ok(())).is_ok());
        assert!(!state.bib_wartet.load(Ordering::Acquire));
        assert_eq!(
            [1, 2, 3, 9].map(marken_pause).map(|d| d.as_secs()),
            [2, 10, 30, 30]
        );
    }

    #[test]
    fn speichern_erfasst_den_stand_in_schreibreihenfolge() {
        use std::sync::mpsc;
        use std::time::Duration;

        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.mit_bibliothek(|bibliothek| {
            *bibliothek = crate::bibliothek::Bibliothek {
                eintraege: vec![crate::bibliothek::Eintrag {
                    pfad: "C:\\musik\\spur.wav".to_string(),
                    name: "Alt".to_string(),
                    ..Default::default()
                }],
                ..Default::default()
            };
        });

        // Ein frueherer Schreiber haelt die Reihenfolge. Der neue Save muss vor seiner
        // Serialisierung warten.
        let ordnung = state
            .bib_schreiber
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        let (gestartet_tx, gestartet_rx) = mpsc::channel();
        let (text_tx, text_rx) = mpsc::channel();
        let save_state = Arc::clone(&state);
        let save = std::thread::spawn(move || {
            gestartet_tx.send(()).unwrap();
            save_state
                .speichere_bibliothek_mit(|_, text| {
                    text_tx.send(text.to_string()).unwrap();
                    Ok(())
                })
                .unwrap();
        });
        gestartet_rx.recv().unwrap();
        std::thread::sleep(Duration::from_millis(50));
        state.mit_bibliothek(|bibliothek| {
            bibliothek.eintraege[0].name = "Neu".to_string();
        });
        drop(ordnung);

        save.join().unwrap();
        let text = text_rx.recv().unwrap();
        assert!(
            text.contains("\"name\": \"Neu\""),
            "gespeichert wurde: {text}"
        );
        assert!(!text.contains("\"name\": \"Alt\""));
    }

    /// Das Schloss ist frei, während auf die Platte gewartet wird.
    ///
    /// Denselben Mutex nimmt der Statusbericht (`aufnahme_status`, `aufnahme_quelle`),
    /// zehnmal je Sekunde. Ein `recStop`, der es hielte, fröre die ganze Statusausgabe
    /// für die Dauer eines Plattenzugriffs ein.
    #[test]
    fn nimm_heraus_gibt_das_schloss_sofort_zurueck() {
        /// Steht für den `join` auf den Schreib-Thread.
        struct LangsamesEnde;
        impl Drop for LangsamesEnde {
            fn drop(&mut self) {
                std::thread::sleep(std::time::Duration::from_millis(500));
            }
        }

        /// Wie lange ein zweiter Thread auf das Schloss wartet, während der
        /// erste den Inhalt herausnimmt und fallen lässt.
        fn warte_zeit(im_schloss: bool) -> std::time::Duration {
            let halter: Arc<Mutex<Option<LangsamesEnde>>> =
                Arc::new(Mutex::new(Some(LangsamesEnde)));
            let los = Arc::new(std::sync::Barrier::new(2));

            let leser = {
                let halter = Arc::clone(&halter);
                let los = Arc::clone(&los);
                std::thread::spawn(move || {
                    los.wait();
                    // Genau das tut der Statusbericht: einmal kurz
                    // hineinsehen.
                    let start = std::time::Instant::now();
                    let _ = halter
                        .lock()
                        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
                        .is_some();
                    start.elapsed()
                })
            };

            if im_schloss {
                let mut gehalten = halter
                    .lock()
                    .unwrap_or_else(|vergiftet| vergiftet.into_inner());
                los.wait();
                // Der Leser wartet ab hier. Das Fallenlassen geschieht
                // unter dem Schloss — der Fehler, um den es geht.
                drop(gehalten.take());
            } else {
                let genommen = nimm_heraus(&halter);
                los.wait();
                // Das Schloss ist längst zurück; erst jetzt wird gewartet.
                drop(genommen);
            }

            leser.join().expect("Lesethread")
        }

        let frei = warte_zeit(false);
        assert!(
            frei < std::time::Duration::from_millis(200),
            "der Statusbericht musste {frei:?} auf das Schloss warten"
        );

        let blockiert = warte_zeit(true);
        assert!(
            blockiert >= std::time::Duration::from_millis(300),
            "die Kontrolle blockierte nur {blockiert:?} — dann misst der Test oben nichts"
        );
        assert!(
            blockiert > frei * 3,
            "vorher {blockiert:?}, nachher {frei:?} — der Unterschied ist zu klein, um etwas zu belegen"
        );
    }

    /// Der Überschreibschutz schlägt an, bevor eine Datei entsteht.
    ///
    /// Der gefährliche Fall ist der zweite Name. Wer erst anlegt und dann prüft, hat
    /// die alte Aufnahme schon halb ersetzt — ein Set lässt sich nicht wiederholen.
    #[test]
    fn der_ueberschreibschutz_sieht_beide_namen_an() {
        let ordner = crate::testordner::Testordner::neu(&format!(
            "test-ueberschreib-{:?}",
            std::thread::current().id()
        ));
        let master = ordner.join("mein-set.wav");
        let mikro = crate::aufnahme::mikro_pfad(&master);

        // Beide frei: alle drei Quellen kommen durch.
        for q in [
            Aufnahmequelle::Master,
            Aufnahmequelle::Mikrofon,
            Aufnahmequelle::Beides,
        ] {
            assert!(
                pruefe_beide_frei(&master, q).is_ok(),
                "bei freien Namen darf nichts abgewiesen werden ({q:?})"
            );
        }

        // Nur die MIKROFON-Datei liegt da. Der Master-Name ist frei - und
        // trotzdem muss `beides` absagen.
        std::fs::write(&mikro, b"von gestern").expect("Koeder");
        assert!(
            pruefe_beide_frei(&master, Aufnahmequelle::Master).is_ok(),
            "eine reine Master-Aufnahme darf der Mikrofonname nicht aufhalten"
        );
        let grund = pruefe_beide_frei(&master, Aufnahmequelle::Beides)
            .expect_err("die Mikrofonspur von gestern muss auffallen");
        assert!(
            grund.contains("mein-set-mikro.wav"),
            "die Absage muss den Namen nennen, der im Weg liegt: {grund}"
        );
        assert!(
            !master.exists(),
            "der Schutz hat zu spaet gegriffen - die Master-Datei steht schon da"
        );
        assert_eq!(
            std::fs::read_to_string(&mikro).expect("Koeder lesbar"),
            "von gestern",
            "die alte Aufnahme wurde angefasst"
        );

        // Und umgekehrt: liegt der Master da, sagt auch `master` ab.
        let _ = std::fs::remove_file(&mikro);
        std::fs::write(&master, b"von gestern").expect("Koeder");
        assert!(
            pruefe_beide_frei(&master, Aufnahmequelle::Master).is_err(),
            "eine vorhandene Master-Datei muss auffallen"
        );
        assert!(
            pruefe_beide_frei(&master, Aufnahmequelle::Mikrofon).is_ok(),
            "eine reine Mikrofonaufnahme darf der Master-Name nicht aufhalten"
        );

        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Der Grund kommt aus dem laufenden Bericht, nicht erst aus dem `recStop`.
    ///
    /// Ohne Aufnahme muss `None` herauskommen, und mit einer heilen Aufnahme auch —
    /// sonst bestünde der Test auch dann, wenn die Auskunft ab sofort immer einen Satz
    /// gäbe, und jede ruhige Aufnahme trüge einen roten Kasten.
    #[test]
    fn der_grund_einer_gestorbenen_aufnahme_steht_im_laufenden_bericht() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert_eq!(
            s.aufnahme_fehler(),
            None,
            "Kontrolle eins: ohne laufende Aufnahme gibt es keinen Grund"
        );

        let ordner = crate::testordner::Testordner::neu(&format!(
            "test-recfehler-{:?}",
            std::thread::current().id()
        ));

        // Die heile Aufnahme zuerst - Kontrolle zwei. Grenze gibt es
        // keine, also schreibt sie brav mit.
        let heil_pfad = ordner.join("heil.wav");
        let (mut heil_sender, heil_empf) = rtrb::RingBuffer::<f32>::new(48_000);
        let (heil_tx, _heil_rx) = std::sync::mpsc::channel();
        let heil = crate::aufnahme::Aufnahme::starte(&heil_pfad, 48_000, 2, heil_empf, heil_tx)
            .expect("die heile Aufnahme startet");
        for _ in 0..240 {
            let _ = heil_sender.push(0.1);
            let _ = heil_sender.push(0.1);
        }
        *s.aufnahme.lock().unwrap_or_else(|v| v.into_inner()) = Some(heil);
        assert_eq!(
            s.aufnahme_fehler(),
            None,
            "Kontrolle zwei: eine Aufnahme, der nichts fehlt, meldet nichts"
        );
        if let Some(a) = nimm_heraus(&s.aufnahme) {
            a.beende().expect("die heile Aufnahme endet ohne Schaden");
        }

        // Und jetzt die gestorbene. Grenze 0: Der Kopf steht, der erste Datenblock
        // scheitert.
        let pfad = ordner.join("stirbt.wav");
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(48_000);
        let (tx, _rx) = std::sync::mpsc::channel();
        let a = crate::aufnahme::Aufnahme::starte_mit_grenze(&pfad, 48_000, 2, empfaenger, tx, 0)
            .expect("der Start gelingt - der Kopf laesst sich schreiben");
        let status = std::sync::Arc::clone(&a.status);
        for _ in 0..960 {
            let _ = sender.push(0.5);
            let _ = sender.push(0.5);
        }
        // Auf den Zustand warten, nicht auf die Uhr.
        let mut gestorben = false;
        for _ in 0..600 {
            if !status.laeuft.load(Ordering::Relaxed) {
                gestorben = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(gestorben, "der Schreiber muss am Schreibfehler enden");

        // Der Griff bleibt im Zustand stehen, genau wie im echten
        // Ablauf: Nur ein `recStop` nimmt ihn heraus.
        *s.aufnahme.lock().unwrap_or_else(|v| v.into_inner()) = Some(a);

        let grund = s
            .aufnahme_fehler()
            .expect("der laufende Bericht MUSS den Grund tragen");
        assert!(
            grund.contains("Master:"),
            "er sagt, welche der beiden Dateien es traf: {grund}"
        );
        assert!(
            grund.contains("Schreiben fehlgeschlagen"),
            "und traegt den Grund des Schreibers unveraendert weiter: {grund}"
        );
        // Kein Dateiname. Nach einer `MAX_BYTES`-Teilung schreibt der Thread in
        // `…-2.wav`, und genau die ist es, an der „Folgedatei nicht anlegbar" scheitert.
        assert!(
            !grund.contains(".wav"),
            "ein Name, der nach drei Stunden Set nicht mehr stimmt, gehoert \
             nicht in den laufenden Bericht: {grund}"
        );
        assert!(
            grund.contains("Aufnahme beenden"),
            "und sagt, was jetzt zu tun ist - der Griff steht noch: {grund}"
        );
        assert!(
            s.aufnahme_status().is_some(),
            "aufnahmeLaeuft bleibt wahr, solange der Griff steht - sonst \
             faende der Mensch keinen Knopf mehr, der die Datei schliesst"
        );

        let _ = nimm_heraus(&s.aufnahme);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ein Gerätewechsel mitten im Bericht. Eine Aufnahme vom Rechner hält ihn nicht auf, also kann er beginnen, während der
    /// Bericht den Audio-Griff hält. Läse der Bericht den Griff dann noch einmal, warteten beide aufeinander, und mit ihnen jeder
    /// Befehl.
    #[test]
    fn ein_geraetewechsel_mitten_im_bericht_laesst_nichts_stehen() {
        use std::sync::mpsc;
        use std::time::Duration;

        fn bis(was: &str, gilt: impl Fn() -> bool) {
            let ende = Instant::now() + Duration::from_secs(10);
            while !gilt() {
                assert!(Instant::now() < ende, "nie eingetreten: {was}");
                std::thread::sleep(Duration::from_millis(1));
            }
        }

        let ordner = crate::testordner::Testordner::neu("rechneraufnahme-wechsel");
        let state = crate::server::rechneraufnahme::tests::zustand(&ordner, true);
        let halt = state.aufnahme.lock().unwrap();
        let (melde, gemeldet) = mpsc::channel();
        let fuer_bericht = Arc::clone(&state);
        std::thread::spawn(move || {
            let bericht = fuer_bericht.status().map(|b| b.audio);
            let _ = melde.send(bericht.map(|a| (a.aufnahme_laeuft, a.aufnahme_frames)));
        });
        bis("der Bericht hält den Griff", || {
            state.audio.try_write().is_err()
        });
        let (neu, _ring) = AudioHandle::fuer_test(64);
        let fuer_wechsel = Arc::clone(&state);
        let wechsel = std::thread::spawn(move || drop(fuer_wechsel.tausche_audio(neu)));
        // Wartet ein Schreiber, kommt kein neuer Leser mehr hinein.
        bis("der Wechsel wartet auf den Bericht", || {
            state.audio.try_read().is_err()
        });
        drop(halt);
        let (laeuft, frames) = gemeldet
            .recv_timeout(Duration::from_secs(10))
            .expect("Bericht und Gerätewechsel warten aufeinander")
            .expect("Bericht");
        assert!(laeuft && frames > 0);
        wechsel.join().unwrap();
        // Am neuen Ausgang läuft sie weiter.
        assert!(state.status().unwrap().audio.aufnahme_laeuft);
        assert_eq!(state.beende_aufnahmen().unwrap().len(), 1);
    }

    /// Jede Absichtsänderung zählt hoch, und jedes Deck für sich.
    ///
    /// Der Zähler sitzt in `vergiss_track` und nicht bei dessen zwei Aufrufern:
    /// `unloadTrack` und das Abschalten eines Kanals sind zwei Wege zu derselben
    /// Absicht, und zwei Zählstellen wären irgendwann verschieden.
    #[test]
    fn jede_absichtsaenderung_zaehlt_hoch_und_jedes_deck_fuer_sich() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        let a = DeckId::A;
        let b = DeckId::B;

        assert_eq!(s.deck_generation(a), 0, "vor dem ersten Befehl: null");

        // Ein Ladevorgang meldet sich an und bekommt eine eigene Zahl.
        let g1 = s.neue_deck_generation(a);
        assert_eq!(s.deck_generation(a), g1, "seine Zahl gilt");

        // Ein zweiter ueberholt ihn.
        let g2 = s.neue_deck_generation(a);
        assert!(g2 > g1, "die neuere Absicht traegt die groessere Zahl");
        assert_ne!(
            s.deck_generation(a),
            g1,
            "der erste ist nicht mehr der aktuelle"
        );

        // Und ein Entladen ebenso - ueber `vergiss_track`, nicht daneben.
        let vor_dem_entladen = s.deck_generation(a);
        s.vergiss_track(a);
        assert!(
            s.deck_generation(a) > vor_dem_entladen,
            "vergiss_track muss hochzaehlen - sonst laedt ein Ladevorgang \
             auf ein Deck, das entladen werden sollte"
        );

        // Kontrolle: Deck B hat davon nichts mitbekommen.
        assert_eq!(
            s.deck_generation(b),
            0,
            "ein Entladen auf A darf einen Ladevorgang auf B nicht abwuergen"
        );
        let gb = s.neue_deck_generation(b);
        s.vergiss_track(a);
        assert_eq!(
            s.deck_generation(b),
            gb,
            "und auch danach nicht - die Decks zaehlen getrennt"
        );
    }

    /// Ein Sync-Bezug gehoert zum geladenen Track. Sonst kann nach dem
    /// Verkleinern der Kanalzahl ein unsichtbares Deck Master bleiben und
    /// alle sichtbaren Sync-Knoepfe wirkungslos machen.
    #[test]
    fn track_vergessen_entfernt_seinen_sync_bezug_aber_nicht_den_der_anderen() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        let a = DeckId::A;
        let b = DeckId::B;

        s.setze_sync_master(Some(a));
        s.setze_sync_dauer(a, true);
        s.starte_korrektur(a, 1.04, 5.0);
        s.setze_sync_dauer(b, true);
        s.starte_korrektur(b, 0.98, 5.0);

        s.vergiss_track(a);

        assert_eq!(s.sync_master(), None, "ein entladenes Deck fuehrt nicht");
        assert!(!s.sync_dauer(a), "sein Halten-Schalter geht aus");
        assert!(
            s.korrektur_rest(a).is_none(),
            "seine Pitch-Korrektur darf nicht auf den naechsten Track uebergehen"
        );
        assert!(s.sync_dauer(b), "Deck B bleibt unabhaengig eingestellt");
        assert!(
            s.korrektur_rest(b).is_some(),
            "eine Korrektur auf Deck B wird nicht nebenbei geloescht"
        );
    }

    /// Welche Quelle was mitschreibt — die eine Tabelle, an der alles hängt.
    #[test]
    fn die_quelle_sagt_was_mitgeschrieben_wird() {
        assert!(
            Aufnahmequelle::default() == Aufnahmequelle::Master,
            "Vorgabe"
        );
        assert!(Aufnahmequelle::Master.mit_master() && !Aufnahmequelle::Master.mit_mikrofon());
        assert!(!Aufnahmequelle::Mikrofon.mit_master() && Aufnahmequelle::Mikrofon.mit_mikrofon());
        assert!(Aufnahmequelle::Beides.mit_master() && Aufnahmequelle::Beides.mit_mikrofon());
    }

    #[test]
    fn titelmarken_folgen_dem_titel_auf_jedes_deck_und_gehen_mit_ihm() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        let deck_c = DeckId::neu(2).unwrap();
        let marke = crate::bibliothek::TitelMarke {
            id: 1,
            name: "Drop".into(),
            s: 61.5,
        };
        s.setze_deck_pfad(DeckId::A, Some("C:\\musik\\eins.wav".into()));
        s.setze_deck_pfad(deck_c, Some("C:\\musik\\eins.wav".into()));
        s.setze_deck_pfad(DeckId::B, Some("C:\\musik\\zwei.wav".into()));
        let decks = s.titel_marken_verteilen("C:\\musik\\eins.wav", std::slice::from_ref(&marke));
        assert_eq!(decks, vec![DeckId::A, deck_c]);
        assert_eq!(s.titel_marken(deck_c), vec![marke.clone()]);
        assert!(
            s.titel_marken(DeckId::B).is_empty(),
            "ein anderer Titel bleibt leer"
        );

        let lage = s.titel_lage();
        assert_eq!(lage[DeckId::A.index()].0, vec![marke.clone()]);
        assert_eq!(lage[DeckId::A.index()].1, vec![deck_c], "A nennt C");
        assert_eq!(lage[deck_c.index()].1, vec![DeckId::A], "C nennt A");
        assert!(
            lage[DeckId::B.index()].1.is_empty(),
            "B teilt mit niemandem"
        );

        s.setze_deck_pfad(deck_c, Some("C:\\musik\\drei.wav".into()));
        assert!(s.titel_marken(deck_c).is_empty());
        assert!(s.titel_lage()[DeckId::A.index()].1.is_empty());
        assert_eq!(s.titel_marken(DeckId::A), vec![marke]);
    }

    #[test]
    fn hotcues_werden_je_deck_getrennt_gehalten() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert!(s.hotcue(DeckId::A, 0).is_none(), "am Anfang leer");

        assert!(s.setze_hotcue(DeckId::A, 3, Some(12.5)));
        assert_eq!(s.hotcue(DeckId::A, 3), Some(12.5));
        assert!(
            s.hotcue(DeckId::B, 3).is_none(),
            "Deck B ist nicht betroffen"
        );

        // Löschen über None.
        assert!(s.setze_hotcue(DeckId::A, 3, None));
        assert!(s.hotcue(DeckId::A, 3).is_none());
    }

    #[test]
    fn unsinnige_hotcues_werden_abgewiesen() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert!(
            !s.setze_hotcue(DeckId::A, ANZAHL_HOTCUES, Some(1.0)),
            "Index zu gross"
        );
        assert!(s.hotcue(DeckId::A, ANZAHL_HOTCUES).is_none());
        // NaN und negative Zeiten werden still verworfen, nicht gespeichert.
        assert!(s.setze_hotcue(DeckId::A, 0, Some(f64::NAN)));
        assert!(s.hotcue(DeckId::A, 0).is_none());
        assert!(s.setze_hotcue(DeckId::A, 0, Some(-1.0)));
        assert!(s.hotcue(DeckId::A, 0).is_none());
    }

    #[test]
    fn entladen_loescht_alle_hotcues() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        for i in 0..ANZAHL_HOTCUES {
            s.setze_hotcue(DeckId::A, i, Some(i as f64));
        }
        s.loesche_hotcues(DeckId::A);
        assert!(s.hotcues(DeckId::A).iter().all(|h| h.is_none()));
    }

    #[test]
    fn wellenform_url_passt_zur_route() {
        // Die Adresse, die der Zustand nennt, muss die Route auflösen können.
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        for d in DeckId::alle() {
            let url = s.setze_wellenform(d, vec![1, 2, 3]);
            let ohne_query = url.split('?').next().unwrap_or_default();
            let segment = ohne_query.strip_prefix("/wellenform/").expect("Präfix");
            assert_eq!(
                DeckId::von_kurz(segment),
                Some(d),
                "Route könnte {url} nicht auflösen"
            );
            assert!(url.contains("?v="), "Cache-Buster fehlt: {url}");
            assert_eq!(s.wellenform(d).as_deref(), Some(&[1u8, 2, 3][..]));
        }
    }

    #[test]
    fn wellenform_laesst_sich_wieder_loeschen() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert!(s.wellenform(DeckId::A).is_none(), "am Anfang ist nichts da");
        s.setze_wellenform(DeckId::A, vec![9; 8]);
        assert!(s.wellenform(DeckId::A).is_some());
        s.loesche_wellenform(DeckId::A);
        assert!(s.wellenform(DeckId::A).is_none());
        assert!(
            s.wellenform(DeckId::B).is_none(),
            "Deck B war nie betroffen"
        );
    }

    #[test]
    fn jedes_ablegen_erhoeht_die_nummer() {
        // Ohne wachsende Nummer zeigt der Browser beim zweiten Track die
        // Wellenform des ersten.
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        let a = s.setze_wellenform(DeckId::A, vec![1]);
        let b = s.setze_wellenform(DeckId::A, vec![2]);
        assert_ne!(a, b, "zwei Ablagen dürfen nicht dieselbe URL ergeben");
    }

    #[test]
    fn token_hat_die_erwartete_laenge_und_ist_nicht_konstant() {
        let a = zufalls_token().unwrap();
        let b = zufalls_token().unwrap();
        assert_eq!(a.len(), TOKEN_BYTES * 2);
        assert!(a.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(a, b, "zwei Token dürfen nicht gleich sein");
    }

    #[test]
    fn tokenvergleich_akzeptiert_nur_das_echte() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert!(s.token_stimmt(&s.token));
        assert!(!s.token_stimmt(""));
        assert!(!s.token_stimmt("falsch"));
        let mut fast = s.token.clone();
        fast.pop();
        fast.push('f');
        // Auch ein Token, das sich nur im letzten Zeichen unterscheidet, wird abgelehnt.
        if fast != s.token {
            assert!(!s.token_stimmt(&fast));
        }
    }

    #[test]
    fn sitzungsnummern_zaehlen_hoch() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert_eq!(s.next_session_id(), 1);
        assert_eq!(s.next_session_id(), 2);
    }

    #[tokio::test]
    async fn der_beenden_ausloeser_weckt_den_wartenden() {
        use std::time::Duration;
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();

        // Kontrolle zuerst: Ohne Anforderung darf die Wartefunktion nicht
        // zurückkehren. Ohne diese Hälfte würde der Test auch dann bestehen,
        // wenn `warte_auf_beenden` sofort fertig wäre — und dann führe die
        // Engine schon beim Start herunter.
        let ohne = tokio::time::timeout(Duration::from_millis(200), s.warte_auf_beenden()).await;
        assert!(
            ohne.is_err(),
            "ohne Anforderung kehrte die Wartefunktion zurück — der Auslöser misst nichts"
        );

        s.beenden_anfordern();
        let mit = tokio::time::timeout(Duration::from_secs(2), s.warte_auf_beenden()).await;
        assert!(
            mit.is_ok(),
            "nach beenden_anfordern() muss die Wartefunktion zurückkehren"
        );
    }

    #[tokio::test]
    async fn die_anforderung_gilt_auch_vor_dem_warten() {
        use std::time::Duration;
        // Der Handler löst aus, bevor `schlusssignal()` überhaupt wartet —
        // `notify_one` hinterlegt dafür ein Guthaben. Ginge das verloren,
        // liefe die Engine nach dem Befehl einfach weiter.
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        s.beenden_anfordern();
        let mit = tokio::time::timeout(Duration::from_millis(200), s.warte_auf_beenden()).await;
        assert!(mit.is_ok(), "das Guthaben ging verloren");
    }

    #[test]
    fn erlaubte_herkunft_wird_aus_der_adresse_abgeleitet() {
        let s = AppState::mit_audio("127.0.0.1:7788", None, None, false).unwrap();
        assert_eq!(s.allowed_origins, vec!["http://127.0.0.1:7788".to_string()]);
        assert_eq!(s.allowed_hosts, vec!["127.0.0.1:7788".to_string()]);
    }

    /// Der Aufnahmeordner ist eine Wurzel — und ein anderer Ordner als der
    /// Datenordner.
    ///
    /// Verglichen wird gegen `aufnahmen::ordner()`, nicht gegen den Text „aufnahmen".
    /// `HADES_AUFNAHMEN` kann den Vorgabenamen ändern.
    #[test]
    fn der_aufnahmeordner_ist_eine_eigene_wurzel() {
        let wurzeln = wurzeln_aus_umgebung();
        let aufnahmen = super::super::aufnahmen::ordner();
        assert!(
            wurzeln.contains(&aufnahmen),
            "der Aufnahmeordner {aufnahmen:?} fehlt in den Wurzeln {wurzeln:?}"
        );

        let daten = crate::orte::daten();
        assert!(
            wurzeln.contains(&daten),
            "der Datenordner {daten:?} fehlt in den Wurzeln {wurzeln:?}"
        );

        // Kontrolle zur Behauptung selbst.
        assert_ne!(
            aufnahmen, daten,
            "Aufnahme- und Datenordner sind zwei verschiedene Ordner"
        );
    }

    /// Die Klangvorschau von Kokytos spielt eine Datei, die bei der Oberfläche liegt. In `/Applications` deckt sie kein
    /// Benutzerordner mit ab, also braucht sie ihre eigene Wurzel, und zwar nur ihren Ordner.
    #[test]
    fn die_uebungsstimme_liegt_in_einer_eigenen_wurzel() {
        let wurzeln = wurzeln_aus_umgebung();
        let ui = crate::orte::ui();
        assert!(
            wurzeln.contains(&ui.join("klang")),
            "der Klangordner der Oberfläche fehlt in den Wurzeln {wurzeln:?}"
        );
        assert!(
            !wurzeln.contains(&ui),
            "die ganze Oberfläche ist keine Wurzel"
        );
    }

    /// Der Zustand baut auf einem Faden mit 1 MiB Stapel — so viel hat unter
    /// Windows der Hauptfaden, auf dem `main` ihn baut (`#[tokio::main]`).
    ///
    /// Der Debug-Bau ist die strengere Bedingung: Er legt mehr Zwischenkopien an als
    /// der Release-Bau.
    #[test]
    fn der_zustand_baut_auf_einem_faden_mit_einem_mebibyte_stapel() {
        let groesse = size_of::<AppState>();
        println!("AppState: {groesse} Byte");
        assert!(
            groesse < 256 * 1024,
            "der Zustand wiegt {groesse} Byte - grosse Felder gehoeren auf den Haufen"
        );
        let faden = std::thread::Builder::new()
            .stack_size(1024 * 1024)
            .spawn(|| AppState::mit_audio("127.0.0.1:7796", None, None, false).is_ok())
            .expect("Faden mit 1 MiB Stapel");
        assert!(
            faden.join().expect("der Bau laeuft nicht ueber den Stapel"),
            "der Zustand baut"
        );
    }

    /// Was ein Spiegel wiegt — gemessen, nicht gerechnet.
    ///
    /// Es gibt siebzehn davon, und sie liegen alle vom Start an im `AppState` — anders
    /// als der `Sequenzer` selbst, der erst beim Umschalten entsteht. Wäre ein Spiegel
    /// so schwer wie ein Sequenzer (rund ein Megabyte), wäre das eine schlechte
    /// Entscheidung.
    #[test]
    fn was_ein_spiegel_wiegt() {
        use crate::haufenzaehler;

        // Einmal warmlaufen: Der erste Aufbau zieht einmalige Kosten hoch,
        // die kein zweiter Spiegel noch einmal zahlt.
        let _ = SeqSpiegel::neu();
        haufenzaehler::nullen();
        let spiegel = SeqSpiegel::neu();
        let haufen = haufenzaehler::gezaehlt();
        // Gebraucht, sonst darf der Übersetzer den Aufbau wegwerfen.
        assert_eq!(spiegel.seq_platz(), 0);
        drop(spiegel);

        let struktur = size_of::<SeqSpiegel>();
        let alle = struktur * SEQ_ADRESSEN;
        println!(
            "SeqSpiegel: Struktur {struktur} Byte, Haufen {haufen} Byte, \
             {SEQ_ADRESSEN} Stueck = {alle} Byte ({:.1} kB)",
            alle as f64 / 1024.0
        );

        // Ein Sequenzer wiegt rund ein Megabyte (gemessen in
        // `was_ein_sequenzer_wiegt`). Ein Spiegel muss um Grössenordnungen
        // darunter bleiben, sonst ist „siebzehn davon vom Start an" falsch.
        assert!(
            struktur < 100_000,
            "ein Spiegel wiegt {struktur} Byte — das ist zu viel fuer siebzehn Stueck"
        );
        // Und der Haufen bleibt beim frischen Spiegel klein: Alle
        // `Option<String>`, `Option<PathBuf>` und `Option<GeteilterTrack>`
        // sind `None`.
        assert!(
            haufen < 4096,
            "ein frischer Spiegel zieht {haufen} Byte Haufen nach — erwartet fast nichts"
        );
    }

    /// Die Vorgaben eines frischen Spiegels sind die eines frischen
    /// Sequenzers — nicht die Null ihres Typs.
    ///
    /// Der Test steht hier, weil ein abgeleitetes `Default` genau das still
    /// falsch machen würde: Note 0 statt C2, Gate 0 statt 1, Velocity 0
    /// statt der Vorgabe. Ein Sequenzer, dessen Spiegel so aussieht, spielt
    /// nach einem Gerätewechsel Stille.
    #[test]
    fn ein_frischer_spiegel_hat_die_vorgaben_des_sequenzers() {
        let s = SeqSpiegel::neu();
        assert_eq!(s.seq_platz(), 0);
        assert_eq!(s.seq_noten()[0], 36, "Vorgabenote ist C2");
        assert_eq!(s.seq_gates()[0], 1, "Vorgabe-Gate ist ein Sechzehntel");
        assert_eq!(
            s.seq_velocity()[0][0],
            crate::audio::VELOCITY_VORGABE,
            "Vorgabe-Anschlagstaerke"
        );
        assert_eq!(
            s.seq_kette()[0],
            [0, 1],
            "erstes Kettenglied: Platz 0, einmal"
        );
        assert!(!s.seq_muster()[0][0], "ein frisches Muster ist leer");
    }

    /// Jede Adresse hat genau einen Platz, und der globale ist die Null.
    #[test]
    fn jede_adresse_hat_einen_platz() {
        assert_eq!(Seqadresse::Global.index(), 0);
        let mut gesehen = std::collections::BTreeSet::new();
        gesehen.insert(Seqadresse::Global.index());
        for d in DeckId::alle() {
            let i = Seqadresse::Deck(d).index();
            assert!(i < SEQ_ADRESSEN, "Deck {d:?} faellt aus dem Feld: {i}");
            assert!(gesehen.insert(i), "Platz {i} ist doppelt vergeben");
        }
        assert_eq!(
            gesehen.len(),
            SEQ_ADRESSEN,
            "es fehlt ein Platz oder es gibt einen zu viel"
        );
    }
    #[test]
    fn masterverlust_bleibt_nach_stop_und_neuer_take_setzt_ihn_zurueck() {
        use crate::server::protocol::Aufnahmequelle;

        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut auf_sender, auf_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        *handle.aufnahme_puffer.lock().unwrap() = Some(auf_empfaenger);
        let verworfen = Arc::clone(&handle.aufnahme_verworfen);
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("masterverlust-stop");

        state
            .starte_aufnahmen(&ordner.join("erster.wav"), Aufnahmequelle::Master)
            .unwrap();
        // Echte PCM-Frames gehen in den normalen Schreibthread; das Verlustorakel
        // nutzt zusätzlich denselben nimm_auf-Abgriff mit absichtlich vollem Ring.
        auf_sender.push(0.1).unwrap();
        auf_sender.push(-0.1).unwrap();
        assert_eq!(state.status().unwrap().audio.master_aufnahme_verworfen, 0);
        crate::audio::voller_aufnahmering_fuer_test(&verworfen);
        assert_eq!(verworfen.load(Ordering::Relaxed), 2);
        // Der Verlust entsteht unmittelbar vor dem tatsächlichen Stop/Join.
        state.beende_aufnahmen().unwrap();
        let beendet = state.status().unwrap();
        assert!(!beendet.audio.aufnahme_laeuft);
        assert_eq!(beendet.audio.master_aufnahme_verworfen, 2);
        // Kontrolle mit map_or(0): Der laufende Bericht bewahrt nach Herausnahme keinen
        // Endverlust.
        assert_eq!(beendet.audio.aufnahme_verworfen, 0);
        assert_eq!(state.aufnahme_status().map_or(0, |s| s.1), 0);
        assert_ne!(
            beendet.audio.master_aufnahme_verworfen,
            beendet.audio.aufnahme_verworfen
        );
        let json = serde_json::to_value(&beendet.audio).unwrap();
        assert_eq!(json["masterAufnahmeVerworfen"], 2);

        // Der echte Start holt den zurückgegebenen Lesegriff und setzt den
        // vorhandenen Callback-Zähler zurück; kein Test-Store simuliert den Reset.
        state
            .starte_aufnahmen(&ordner.join("zweiter.wav"), Aufnahmequelle::Master)
            .unwrap();
        assert_eq!(verworfen.load(Ordering::Relaxed), 0);
        let neu = state.status().unwrap();
        assert!(neu.audio.aufnahme_laeuft);
        assert_eq!(neu.audio.master_aufnahme_verworfen, 0);
        state.beende_aufnahmen().unwrap();
        assert_eq!(state.status().unwrap().audio.master_aufnahme_verworfen, 0);
    }

    #[test]
    fn recstop_mit_kennung_beendet_nur_den_bestellten_take_und_nennt_seine_tatsaechlichen_dateien()
    {
        use crate::server::protocol::Aufnahmequelle;
        let (handle, _ring) = AudioHandle::fuer_test(64);
        let (_tx, rx) = rtrb::RingBuffer::<f32>::new(64);
        *handle.aufnahme_puffer.lock().unwrap() = Some(rx);
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("aufnahme-besteller");
        let erst = ordner.join("erst.wav");
        let dann = ordner.join("dann.wav");
        let id1 = state
            .starte_aufnahmen_mit_kennung(&erst, Aufnahmequelle::Master)
            .unwrap();
        assert_eq!(state.status().unwrap().audio.aufnahme_id, Some(id1));
        assert!(state.beende_aufnahmen_mit_kennung(Some(id1 + 1)).is_err());
        assert!(state.aufnahme_status().is_some());
        let (id, pfade) = state.beende_aufnahmen_mit_kennung(Some(id1)).unwrap();
        assert_eq!(id, id1);
        assert_eq!(pfade, vec![erst.display().to_string()]);
        let id2 = state
            .starte_aufnahmen_mit_kennung(&dann, Aufnahmequelle::Master)
            .unwrap();
        assert!(id2 > id1);
        assert!(state.beende_aufnahmen_mit_kennung(Some(id1)).is_err());
        assert!(state.aufnahme_status().is_some());
        let (id, pfade) = state.beende_aufnahmen_mit_kennung(Some(id2)).unwrap();
        assert_eq!(id, id2);
        assert_eq!(pfade, vec![dann.display().to_string()]);
    }

    #[test]
    fn bericht_nennt_vorbereitete_spurwerte_nicht_als_iststand() {
        use crate::projekt::automation::Kurve;
        use crate::schnitt::{Auftrag, BahnPunkt, Pegelbahn, Spur};
        let state = AppState::mit_audio("127.0.0.1:0", None, None, false).unwrap();
        let (handle, _ring) = AudioHandle::fuer_test(64);
        let annahme = crate::server::protocol::SchnittAnnahme {
            stream_generation: handle.stream_generation(),
            nummer: 22,
            lade_generation: 7,
            epoche: 3,
        };
        {
            let mut s = state.schnitt.lock().unwrap();
            s.annahme = Some(annahme);
            s.plan_generation = 7;
            s.epoche = 3;
            s.je_takt = 96_000.0;
            s.frames = 192_000;
            s.plan = Some(Arc::new(crate::schnitt_renderer::Plan::neu(
                crate::schnitt_spieler::Abspielliste {
                    frames: 192_000,
                    je_takt: 96_000.0,
                    abtastrate: 48_000,
                    clips: Vec::new(),
                    ketten: Vec::new(),
                    bahnen: Vec::new(),
                },
                Vec::new(),
            )));
            s.auftrag = Some(Arc::new(Auftrag {
                tempo: 120.0,
                abtastrate: 48_000,
                clips: Vec::new(),
                spuren: vec![Spur {
                    pegelbahn: Pegelbahn::neu([
                        BahnPunkt {
                            takt: 0.0,
                            wert: 0.25,
                            kurve: Kurve::Linear,
                        },
                        BahnPunkt {
                            takt: 2.0,
                            wert: 0.25,
                            kurve: Kurve::Linear,
                        },
                    ])
                    .unwrap(),
                    ..Spur::default()
                }],
                master_db: 0.0,
            }));
        }
        // Eingaben des Berichtstests sind explizite Telemetriefixtures; der echte
        // Sendekern/Callback/PCM-Nachweis steht daneben in callback::schnittquittung_*.
        handle
            .schnitt_stand
            .befehl_angewendet
            .store(22, Ordering::Release);
        handle
            .schnitt_stand
            .epoche_gespielt
            .store(2, Ordering::Relaxed);
        let alt = state.schnitt_status(&handle).unwrap();
        assert!(
            alt.spuren.ist_leer(),
            "neuer Plan bei alter PCM-Epoche darf keine neuen Istwerte nennen"
        );
        assert_eq!(alt.annahme, Some(annahme));
        handle
            .schnitt_stand
            .epoche_gespielt
            .store(3, Ordering::Relaxed);
        let passt = state.schnitt_status(&handle).unwrap();
        let werte: Vec<_> = passt.spuren.spuren().copied().collect();
        assert_eq!(werte.len(), 1);
        assert_eq!(werte[0].wert, 0.25);
        handle
            .schnitt_stand
            .befehl_angewendet
            .store(23, Ordering::Release);
        assert!(
            state.schnitt_status(&handle).unwrap().spuren.ist_leer(),
            "neueres anderes Ticket ist keine nachträgliche Packbestätigung"
        );
        state.schnitt.lock().unwrap().annahme = Some(crate::server::protocol::SchnittAnnahme {
            stream_generation: handle.stream_generation() + 1,
            ..annahme
        });
        assert!(
            state.schnitt_status(&handle).unwrap().spuren.ist_leer(),
            "anderer Stream mit gleicher Nummer und Epoche bleibt unbekannt"
        );
    }

    /// Der echte Start/Stop-Lifecycle behält Master oder Mic bei einem
    /// noch laufenden Abgriff. Statussperren bleiben frei, neuer Start abgewiesen.
    #[test]
    fn stop_timeout_haelt_writer_status_frei_und_neuen_take_zurueck() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        for quelle in [Aufnahmequelle::Master, Aufnahmequelle::Mikrofon] {
            let (handle, _befehle) = AudioHandle::fuer_test(64);
            let (_auf_sender, auf_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
            *handle.aufnahme_puffer.lock().unwrap() = Some(auf_empfaenger);
            let (mikro, _monitor_sender) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
            let (_mic_sender, mic_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
            *handle.mikro.lock().unwrap() = mikro;
            handle.mikro.lock().unwrap().datei_puffer = Some(mic_empfaenger);
            let (an, grenze) = if quelle.mit_master() {
                (
                    Arc::clone(&handle.aufnahme_an),
                    Arc::clone(&handle.aufnahme_grenze),
                )
            } else {
                let mikro = handle.mikro();
                (Arc::clone(&mikro.datei_an), Arc::clone(&mikro.datei_grenze))
            };
            let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
            let ordner = crate::testordner::Testordner::neu("stop-timeout");
            let erste = ordner.join("erster.wav");
            state.starte_aufnahmen(&erste, quelle).unwrap();
            let wache = grenze
                .eintritt(&an)
                .expect("echter laufender Aufnahmeabgriff");
            let (stop_tx, stop_rx) = mpsc::channel();
            let stop_state = Arc::clone(&state);
            let stop = std::thread::spawn(move || {
                stop_tx.send(stop_state.beende_aufnahmen()).unwrap();
            });
            let deadline = Instant::now() + Duration::from_secs(10);
            while an.load(Ordering::SeqCst) {
                assert!(Instant::now() < deadline);
                std::thread::yield_now();
            }
            // Echte Halter/Lifecycle-Schlösser statt Status- oder Writer-Mocks.
            assert!(state.aufnahme.try_lock().is_ok());
            assert!(state.mikro_aufnahme.try_lock().is_ok());
            assert!(state.audio().as_ref().unwrap().mikro.try_lock().is_ok());
            assert!(
                state.aufnahme_folge.try_lock().is_err(),
                "Start und Stop teilen die wirkliche Lifecyclefolge"
            );
            assert!(state.aufnahme_status().is_some());
            assert!(matches!(stop_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
            let fehler = stop_rx
                .recv_timeout(Duration::from_secs(10))
                .unwrap()
                .unwrap_err();
            assert!(fehler.contains("echten Abgriff"));
            stop.join().unwrap();
            assert!(!an.load(Ordering::SeqCst));
            assert_eq!(state.laufende_aufnahmen().len(), 1);
            assert!(state.aufnahme_status().is_some());
            let zweiter = ordner.join("zweiter.wav");
            let abgewiesen = state.starte_aufnahmen(&zweiter, quelle).unwrap_err();
            assert!(abgewiesen.contains("bereits eine Aufnahme"));
            assert!(!zweiter.exists());
            drop(wache);
            state
                .beende_aufnahmen()
                .expect("erneuter Stop nach wirklichem Austritt");
            assert!(state.aufnahme_status().is_none());
            state
                .starte_aufnahmen(&zweiter, quelle)
                .expect("neuer Take erst nach Join");
            state.beende_aufnahmen().unwrap();
            let wirklicher_pfad = if quelle.mit_master() {
                zweiter
            } else {
                crate::aufnahme::mikro_pfad(&zweiter)
            };
            assert_eq!(std::fs::read(wirklicher_pfad).unwrap().len(), 44);
        }
    }

    #[test]
    fn masterfehler_zieht_echten_micwriter_zurueck_und_gibt_ring_erst_dann_frei() {
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        // Kein Masterconsumer: Der Fehler tritt nach erfolgreichem Mic-Start auf.
        let (mut mikro, _monitor_sender) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (_mic_sender, mic_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        mikro.datei_puffer = Some(mic_empfaenger);
        let an = Arc::clone(&mikro.datei_an);
        *handle.mikro.lock().unwrap() = mikro;
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("mic-rueckzug");
        let pfad = ordner.join("beides.wav");
        let fehler = state
            .starte_aufnahmen(&pfad, Aufnahmequelle::Beides)
            .unwrap_err();
        assert!(fehler.contains("Aufnahmepuffer nicht verfügbar"));
        assert!(!an.load(Ordering::SeqCst));
        assert!(state.aufnahme_status().is_none());
        assert!(!pfad.exists());
        assert_eq!(
            std::fs::read(crate::aufnahme::mikro_pfad(&pfad))
                .unwrap()
                .len(),
            44
        );
        let neu = ordner.join("nur-mic.wav");
        state
            .starte_aufnahmen(&neu, Aufnahmequelle::Mikrofon)
            .expect("wirklich zurückgegebener Micconsumer wieder nutzbar");
        state.beende_aufnahmen().unwrap();
        assert_eq!(
            std::fs::read(crate::aufnahme::mikro_pfad(&neu))
                .unwrap()
                .len(),
            44
        );
    }

    #[test]
    fn beides_stop_beendet_writer_erst_nach_beiden_wachen() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (_master_sender, master_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        *handle.aufnahme_puffer.lock().unwrap() = Some(master_empfaenger);
        let (mut mikro, _monitor_sender) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (_mic_sender, mic_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        mikro.datei_puffer = Some(mic_empfaenger);
        let mic_an = Arc::clone(&mikro.datei_an);
        let mic_grenze = Arc::clone(&mikro.datei_grenze);
        *handle.mikro.lock().unwrap() = mikro;
        let master_an = Arc::clone(&handle.aufnahme_an);
        let master_grenze = Arc::clone(&handle.aufnahme_grenze);
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("beide-stopgrenzen");
        let pfad = ordner.join("beides.wav");
        state
            .starte_aufnahmen(&pfad, Aufnahmequelle::Beides)
            .unwrap();
        let master_wache = master_grenze.eintritt(&master_an).unwrap();
        let mic_wache = mic_grenze.eintritt(&mic_an).unwrap();
        let (stop_tx, stop_rx) = mpsc::channel();
        let stop_state = Arc::clone(&state);
        let stop = std::thread::spawn(move || {
            stop_tx.send(stop_state.beende_aufnahmen()).unwrap();
        });
        let deadline = Instant::now() + Duration::from_secs(10);
        while master_an.load(Ordering::SeqCst) || mic_an.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        assert!(state.aufnahme.try_lock().is_ok());
        assert!(state.mikro_aufnahme.try_lock().is_ok());
        assert_eq!(state.laufende_aufnahmen().len(), 2);
        drop(master_wache);
        assert!(!mic_grenze.warte_auf_ruhe(Instant::now()));
        assert!(matches!(stop_rx.try_recv(), Err(mpsc::TryRecvError::Empty)));
        drop(mic_wache);
        let abgeschlossen = stop_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        stop.join().unwrap();
        assert_eq!(abgeschlossen.len(), 2);
        assert!(state.laufende_aufnahmen().is_empty());
        let master_wav = std::fs::read(&pfad).unwrap();
        let mic_wav = std::fs::read(crate::aufnahme::mikro_pfad(&pfad)).unwrap();
        assert_eq!(&master_wav[24..28], &48_000u32.to_le_bytes());
        assert_eq!(&mic_wav[24..28], &44_100u32.to_le_bytes());
        assert_eq!(master_wav.len(), 44);
        assert_eq!(mic_wav.len(), 44);
    }

    #[test]
    fn mikrorueckzug_timeout_haelt_writer_bis_zum_abgriffende() {
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut mikro, _monitor_sender) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (_mic_sender, mic_empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        mikro.datei_puffer = Some(mic_empfaenger);
        let an = Arc::clone(&mikro.datei_an);
        let grenze = Arc::clone(&mikro.datei_grenze);
        *handle.mikro.lock().unwrap() = mikro;
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("mic-rueckzug-timeout");
        let pfad = ordner.join("erster.wav");
        state
            .starte_aufnahmen(&pfad, Aufnahmequelle::Mikrofon)
            .unwrap();
        let wache = grenze.eintritt(&an).unwrap();
        {
            let _folge = state.aufnahme_folge.lock().unwrap();
            let griff = state.audio();
            let fehler = state.raeume_ab(griff.as_ref().unwrap()).unwrap_err();
            assert!(fehler.contains("echten Aufnahmeabgriff"));
            assert!(state.aufnahme.try_lock().is_ok());
            assert!(state.mikro_aufnahme.try_lock().is_ok());
        }
        assert!(!an.load(Ordering::SeqCst));
        assert_eq!(state.laufende_aufnahmen().len(), 1);
        assert!(state.aufnahme_status().is_some());
        drop(wache);
        state.beende_aufnahmen().unwrap();
        let neu = ordner.join("zweiter.wav");
        state
            .starte_aufnahmen(&neu, Aufnahmequelle::Mikrofon)
            .unwrap();
        state.beende_aufnahmen().unwrap();
        assert_eq!(
            std::fs::read(crate::aufnahme::mikro_pfad(&neu))
                .unwrap()
                .len(),
            44
        );
    }
    /// Ein wirklicher Schreibfehler beendet den Reader vor dem Producer.
    /// Spaetere alte Werte duerfen den naechsten Take nicht verschmutzen.
    #[test]
    fn writerfehler_ringrest_gehoert_nicht_in_naechsten_take() {
        use std::time::{Duration, Instant};
        for quelle in [Aufnahmequelle::Master, Aufnahmequelle::Mikrofon] {
            for alter_start in [true, false] {
                let (handle, _befehle) = AudioHandle::fuer_test(64);
                let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(64);
                let (an, grenze, rate) = if quelle.mit_master() {
                    *handle.aufnahme_puffer.lock().unwrap() = Some(consumer);
                    (
                        Arc::clone(&handle.aufnahme_an),
                        Arc::clone(&handle.aufnahme_grenze),
                        48_000,
                    )
                } else {
                    let (mut mikro, _monitor_sender) =
                        crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
                    mikro.datei_puffer = Some(consumer);
                    let an = Arc::clone(&mikro.datei_an);
                    let grenze = Arc::clone(&mikro.datei_grenze);
                    *handle.mikro.lock().unwrap() = mikro;
                    (an, grenze, 44_100)
                };
                let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
                let ordner = crate::testordner::Testordner::neu("writerfehler-ringrest");
                let erster = ordner.join("erster.wav");
                let zweiter = ordner.join("zweiter.wav");
                let pfad = |p: &std::path::Path| {
                    if quelle.mit_master() {
                        p.to_path_buf()
                    } else {
                        crate::aufnahme::mikro_pfad(p)
                    }
                };
                let hole_roh = || {
                    // Kontrolle: Platz oder Rueckkanal, dann direkt an den echten Writer, ohne
                    // Consumerreset.
                    let audio_guard = state.audio();
                    let audio = audio_guard.as_ref().unwrap();
                    let consumer = if quelle.mit_master() {
                        audio.aufnahme_puffer.lock().unwrap().take()
                    } else {
                        audio.mikro().datei_puffer.take()
                    };
                    let rueck = if quelle.mit_master() {
                        &state.aufnahme_rueckgabe
                    } else {
                        &state.mikro_rueckgabe
                    };
                    let kanal = rueck.lock().unwrap();
                    (
                        consumer.unwrap_or_else(|| {
                            kanal.1.recv_timeout(Duration::from_secs(10)).unwrap()
                        }),
                        kanal.0.clone(),
                    )
                };
                let binde = |recorder| {
                    if quelle.mit_master() {
                        *state.aufnahme.lock().unwrap() = Some(recorder);
                    } else {
                        *state.mikro_aufnahme.lock().unwrap() = Some(recorder);
                    }
                    an.store(true, Ordering::SeqCst);
                };
                let (consumer, rueck) = hole_roh();
                let recorder = crate::aufnahme::Aufnahme::starte_mit_grenze(
                    &pfad(&erster),
                    rate,
                    2,
                    consumer,
                    rueck,
                    0,
                )
                .unwrap();
                let status = Arc::clone(&recorder.status);
                binde(recorder);
                {
                    let _wache = grenze.eintritt(&an).unwrap();
                    producer
                        .write_chunk_uninit(2)
                        .unwrap()
                        .fill_from_iter([0.5f32, -0.5]);
                }
                let deadline = Instant::now() + Duration::from_secs(10);
                while status.laeuft.load(Ordering::Relaxed) {
                    assert!(
                        Instant::now() < deadline,
                        "echter Writer muss an seiner Schreibgrenze scheitern"
                    );
                    std::thread::yield_now();
                }
                assert!(
                    status
                        .fehler()
                        .unwrap()
                        .contains("Schreiben fehlgeschlagen")
                );
                // Der echte Producer ist weiterhin freigegeben, der Reader weg.
                {
                    let _wache = grenze.eintritt(&an).unwrap();
                    producer
                        .write_chunk_uninit(2)
                        .unwrap()
                        .fill_from_iter([0.75f32, -0.25]);
                }
                assert!(
                    state
                        .beende_aufnahmen()
                        .unwrap_err()
                        .contains("Schreiben fehlgeschlagen")
                );
                assert!(!an.load(Ordering::SeqCst));
                assert!(state.laufende_aufnahmen().is_empty());
                assert_eq!(std::fs::read(pfad(&erster)).unwrap().len(), 44);
                if alter_start {
                    let (consumer, rueck) = hole_roh();
                    assert_eq!(
                        consumer.slots(),
                        2,
                        "das alte Uebergabeprinzip behaelt echte Restwerte"
                    );
                    binde(
                        crate::aufnahme::Aufnahme::starte(
                            &pfad(&zweiter),
                            rate,
                            2,
                            consumer,
                            rueck,
                        )
                        .unwrap(),
                    );
                } else {
                    state.starte_aufnahmen(&zweiter, quelle).unwrap();
                }
                {
                    let _wache = grenze.eintritt(&an).unwrap();
                    producer
                        .write_chunk_uninit(2)
                        .unwrap()
                        .fill_from_iter([0.125f32, -0.375]);
                }
                state.beende_aufnahmen().unwrap();
                let wav = std::fs::read(pfad(&zweiter)).unwrap();
                assert_eq!(wav.len(), if alter_start { 60 } else { 52 });
                let werte: Vec<_> = wav[44..]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|v| f32::from_le_bytes(*v))
                    .collect();
                assert_eq!(
                    werte,
                    if alter_start {
                        vec![0.75, -0.25, 0.125, -0.375]
                    } else {
                        vec![0.125, -0.375]
                    }
                );
            }
        }
    }

    #[test]
    fn ringreset_verweigert_aktiven_oder_nicht_abgeschlossenen_producer() {
        let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(8);
        producer
            .write_chunk_uninit(2)
            .unwrap()
            .fill_from_iter([0.75f32, -0.25]);
        let mut platz = Some(consumer);
        let rueck = Mutex::new(std::sync::mpsc::channel());
        let an = AtomicBool::new(true);
        let grenze = crate::audio::AufnahmeGrenze::default();
        let wache = grenze.eintritt(&an).unwrap();
        assert!(hole_lesegriff(&mut platz, &rueck, &an, &grenze).is_none());
        assert_eq!(platz.as_ref().unwrap().slots(), 2);
        grenze.schalte_ab(&an);
        assert!(hole_lesegriff(&mut platz, &rueck, &an, &grenze).is_none());
        assert_eq!(platz.as_ref().unwrap().slots(), 2);
        drop(wache);
        let (consumer, _) = hole_lesegriff(&mut platz, &rueck, &an, &grenze).unwrap();
        assert_eq!(
            consumer.slots(),
            0,
            "erst der wirklich abgeschlossene Take darf bereinigt werden"
        );
    }
    #[test]
    fn mikrobau_serialisiert_neuen_take_und_bereinigt_alten_rueckkanal() {
        use std::sync::mpsc;
        use std::time::Duration;
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut alt, _alter_monitor) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (_alter_producer, alter_consumer) = rtrb::RingBuffer::<f32>::new(64);
        alt.datei_puffer = Some(alter_consumer);
        let alter_stand = Arc::clone(&alt.stand);
        *handle.mikro.lock().unwrap() = alt;
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("mikrobau-lifecycle");
        let erste = ordner.join("alter.wav");
        state
            .starte_aufnahmen(&erste, Aufnahmequelle::Mikrofon)
            .unwrap();
        state.beende_aufnahmen().unwrap();
        // Der echte alte Writer hat seinen Consumer erst beim Join zurueckgegeben.
        let (mut neu, _neuer_monitor) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (mut neuer_producer, neuer_consumer) = rtrb::RingBuffer::<f32>::new(64);
        neu.datei_puffer = Some(neuer_consumer);
        let neuer_stand = Arc::clone(&neu.stand);
        let neues_an = Arc::clone(&neu.datei_an);
        let neue_grenze = Arc::clone(&neu.datei_grenze);
        let (bau_tx, bau_rx) = mpsc::channel();
        let (weiter_tx, weiter_rx) = mpsc::channel();
        let wechsel_state = Arc::clone(&state);
        let wechsel = std::thread::spawn(move || {
            wechsel_state.setze_mikrofon_mit(|| {
                bau_tx.send(()).unwrap();
                weiter_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                neu
            })
        });
        bau_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(state.aufnahme_folge.try_lock().is_err());
        assert!(state.aufnahme.try_lock().is_ok());
        assert!(state.mikro_aufnahme.try_lock().is_ok());
        assert!(state.audio().as_ref().unwrap().mikro.try_lock().is_ok());
        assert!(Arc::ptr_eq(
            &state.audio().as_ref().unwrap().mikro().stand,
            &alter_stand
        ));
        let zweiter = ordner.join("neuer.wav");
        let start_pfad = zweiter.clone();
        let (start_tx, start_rx) = mpsc::channel();
        let (fertig_tx, fertig_rx) = mpsc::channel();
        let start_state = Arc::clone(&state);
        let start = std::thread::spawn(move || {
            start_tx.send(()).unwrap();
            fertig_tx
                .send(start_state.starte_aufnahmen(&start_pfad, Aufnahmequelle::Mikrofon))
                .unwrap();
        });
        start_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(matches!(
            fertig_rx.try_recv(),
            Err(mpsc::TryRecvError::Empty)
        ));
        assert!(!crate::aufnahme::mikro_pfad(&zweiter).exists());
        weiter_tx.send(()).unwrap();
        wechsel.join().unwrap().unwrap();
        fertig_rx
            .recv_timeout(Duration::from_secs(10))
            .unwrap()
            .unwrap();
        start.join().unwrap();
        assert!(Arc::ptr_eq(
            &state.audio().as_ref().unwrap().mikro().stand,
            &neuer_stand
        ));
        assert!(
            matches!(
                state.mikro_rueckgabe.lock().unwrap().1.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ),
            "alter Ring muss nach altem Join und vor neuem Take aus dem Rueckkanal entfernt sein"
        );
        {
            let _wache = neue_grenze.eintritt(&neues_an).unwrap();
            neuer_producer
                .write_chunk_uninit(2)
                .unwrap()
                .fill_from_iter([0.125f32, -0.375]);
        }
        state.beende_aufnahmen().unwrap();
        let wav = std::fs::read(crate::aufnahme::mikro_pfad(&zweiter)).unwrap();
        assert_eq!(wav.len(), 52);
        assert_eq!(&wav[24..28], &44_100u32.to_le_bytes());
        assert_eq!(&wav[44..48], &0.125f32.to_le_bytes());
        assert_eq!(&wav[48..52], &(-0.375f32).to_le_bytes());
    }

    #[test]
    fn mikrowechsel_wartet_auf_tatsaechlichen_stopjoin() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut mikro, _monitor) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(64);
        mikro.datei_puffer = Some(consumer);
        let an = Arc::clone(&mikro.datei_an);
        let grenze = Arc::clone(&mikro.datei_grenze);
        *handle.mikro.lock().unwrap() = mikro;
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("mikrowechsel-stopjoin");
        let pfad = ordner.join("alter.wav");
        state
            .starte_aufnahmen(&pfad, Aufnahmequelle::Mikrofon)
            .unwrap();
        let wache = grenze.eintritt(&an).unwrap();
        let stop_state = Arc::clone(&state);
        let stop = std::thread::spawn(move || stop_state.beende_aufnahmen());
        let deadline = Instant::now() + Duration::from_secs(10);
        while an.load(Ordering::SeqCst) {
            assert!(Instant::now() < deadline);
            std::thread::yield_now();
        }
        let (aufruf_tx, aufruf_rx) = mpsc::channel();
        let bauzahl = Arc::new(AtomicU64::new(0));
        let wechsel_bauzahl = Arc::clone(&bauzahl);
        let wechsel_state = Arc::clone(&state);
        let wechsel = std::thread::spawn(move || {
            aufruf_tx.send(()).unwrap();
            wechsel_state.setze_mikrofon_mit(|| {
                wechsel_bauzahl.fetch_add(1, Ordering::SeqCst);
                crate::audio::eingang::Mikrofon::default()
            })
        });
        aufruf_rx.recv_timeout(Duration::from_secs(10)).unwrap();
        assert!(state.aufnahme_folge.try_lock().is_err());
        assert_eq!(bauzahl.load(Ordering::SeqCst), 0);
        assert!(state.mikro_aufnahme.try_lock().is_ok());
        // Der letzte wirkliche Producerframe muss noch in die alte WAV.
        producer
            .write_chunk_uninit(2)
            .unwrap()
            .fill_from_iter([0.25f32, -0.5]);
        drop(wache);
        stop.join().unwrap().unwrap();
        wechsel.join().unwrap().unwrap();
        assert_eq!(bauzahl.load(Ordering::SeqCst), 1);
        assert!(state.laufende_aufnahmen().is_empty());
        assert!(
            matches!(
                state.mikro_rueckgabe.lock().unwrap().1.try_recv(),
                Err(mpsc::TryRecvError::Empty)
            ),
            "Tausch muss den erst nach Writerjoin zurueckgegebenen alten Consumer entfernen"
        );
        let wav = std::fs::read(crate::aufnahme::mikro_pfad(&pfad)).unwrap();
        assert_eq!(wav.len(), 52);
        assert_eq!(&wav[44..48], &0.25f32.to_le_bytes());
        assert_eq!(&wav[48..52], &(-0.5f32).to_le_bytes());
    }

    #[test]
    fn mikrowechsel_baut_nicht_bei_aufnahme_oder_vorbereitetem_shutdown() {
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let (mut mikro, _monitor) = crate::audio::eingang::Mikrofon::fuer_test_aktiv(44_100);
        let (_producer, consumer) = rtrb::RingBuffer::<f32>::new(64);
        mikro.datei_puffer = Some(consumer);
        let alter_stand = Arc::clone(&mikro.stand);
        *handle.mikro.lock().unwrap() = mikro;
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let ordner = crate::testordner::Testordner::neu("mikrobau-shutdown");
        state
            .starte_aufnahmen(&ordner.join("erster.wav"), Aufnahmequelle::Mikrofon)
            .unwrap();
        let bauzahl = AtomicU64::new(0);
        let bauen = || {
            bauzahl.fetch_add(1, Ordering::SeqCst);
            crate::audio::eingang::Mikrofon::default()
        };
        assert!(
            state
                .setze_mikrofon_mit(bauen)
                .unwrap_err()
                .contains("laufenden Mikrofonaufnahme")
        );
        assert_eq!(bauzahl.load(Ordering::SeqCst), 0);
        state.bereite_beenden_vor().unwrap();
        assert!(
            state
                .setze_mikrofon_mit(bauen)
                .unwrap_err()
                .contains("Engine wird beendet")
        );
        assert_eq!(bauzahl.load(Ordering::SeqCst), 0);
        assert!(Arc::ptr_eq(
            &state.audio().as_ref().unwrap().mikro().stand,
            &alter_stand
        ));
    }

    #[test]
    fn der_kanalzug_traegt_die_clip_tonhoehe_und_liest_muster_von_frueher() {
        let bass = Stimme::Bass.index();

        let mut json = serde_json::to_value(SeqKanalzug::default()).unwrap();
        assert!(
            json.as_object_mut()
                .unwrap()
                .remove("seqClipTonhoehe")
                .is_some(),
            "die Kontrolle: im Kanalzug von heute steht das Feld"
        );
        let gestern: SeqKanalzug =
            serde_json::from_value(json).expect("ein Kanalzug von gestern bleibt lesbar");
        gestern.pruefe().expect("und gueltig");
        assert_eq!(gestern.mischung().seq_clip_tonhoehe, [0.0; MAX_STIMMEN]);

        // Die Zahl ueberlebt Mischung -> Kanalzug -> Datei -> Mischung.
        let mut m = Mischung::default();
        m.seq_clip_tonhoehe[bass] = -3.5;
        let text = serde_json::to_string(&SeqKanalzug::aus_mischung(&m)).unwrap();
        let zurueck: SeqKanalzug = serde_json::from_str(&text).unwrap();
        zurueck.pruefe().expect("-3,5 Halbtoene sind gueltig");
        assert_eq!(zurueck.mischung().seq_clip_tonhoehe[bass], -3.5);

        // Und sie steht in den Befehlen, die ein geladenes Muster schickt.
        let befehle = zurueck.befehle(Seqadresse::Global, 120.0, 4);
        let tonhoehen: Vec<(usize, f32)> = befehle
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::Seq(_, SeqBefehl::ClipTonhoehe(s, h)) => Some((s.index(), *h)),
                _ => None,
            })
            .collect();
        assert_eq!(
            tonhoehen,
            vec![(0, 0.0), (1, 0.0), (2, 0.0), (bass, -3.5)],
            "eine Tonhoehe je Stimme, in der Reihenfolge der Stimmen"
        );

        // Ausserhalb der Grenze ist das Muster ungueltig.
        m.seq_clip_tonhoehe[0] = crate::audio::CLIP_TONHOEHE_MAX + 1.0;
        assert!(SeqKanalzug::aus_mischung(&m).pruefe().is_err());
    }

    /// Ein Kanalzug mit sechzehn Einträgen je Feld wird gelesen und genau so wieder
    /// geschrieben. Eine Einstellung auf Spur 20 ergibt zwanzig Einträge in jeder Liste
    /// und kommt verlustfrei zurück; 33 Einträge werden mit dem Namen des Feldes
    /// abgewiesen, bevor sie irgendwohin gelangen.
    #[test]
    fn der_kanalzug_bleibt_bei_sechzehn_spuren_byte_fuer_byte_und_waechst_nur_mit_inhalt() {
        let listen = [
            "seqStimmeGainDb",
            "seqStimmeEq",
            "seqStimmeIsolator",
            "seqStimmeFilter",
            "seqStimmeGuete",
            "seqStimmeFilterTyp",
            "seqStimmeSend",
            "seqClipTonhoehe",
        ];
        let laengen = |text: &str| -> Vec<Option<usize>> {
            let wert: serde_json::Value = serde_json::from_str(text).unwrap();
            listen
                .iter()
                .map(|feld| wert[*feld].as_array().map(Vec::len))
                .collect()
        };

        let alt = serde_json::to_string(&SeqKanalzug::default()).unwrap();
        assert_eq!(
            laengen(alt.as_str()),
            vec![Some(crate::audio::ALT_SPURBREITE); listen.len()],
            "ohne Erweiterung sechzehn je Liste"
        );
        let gelesen: SeqKanalzug = serde_json::from_str(&alt).unwrap();
        assert_eq!(
            serde_json::to_string(&gelesen).unwrap(),
            alt,
            "gelesen und wieder geschrieben: Byte fuer Byte"
        );

        // Spur 20 bekommt einen Pegel: zwanzig Eintraege in jeder Liste.
        let mut m = Mischung::default();
        m.seq_stimme_gain_db[19] = -7.5;
        let text = serde_json::to_string(&SeqKanalzug::aus_mischung(&m)).unwrap();
        assert_eq!(laengen(text.as_str()), vec![Some(20); listen.len()]);
        let zurueck: SeqKanalzug = serde_json::from_str(&text).unwrap();
        assert_eq!(zurueck.mischung().seq_stimme_gain_db[19], -7.5);
        assert_eq!(serde_json::to_string(&zurueck).unwrap(), text);

        // Die Breite des Sequenzers traegt auch neutrale Spuren mit (fuer den
        // Bericht) - nie ueber der Decke, nie unter der Altbreite.
        for (wunsch, laenge) in [
            (24usize, 24usize),
            (MAX_STIMMEN + 7, MAX_STIMMEN),
            (3, crate::audio::ALT_SPURBREITE),
        ] {
            let breit = serde_json::to_string(&SeqKanalzug::default().mit_breite(wunsch)).unwrap();
            assert_eq!(
                laengen(breit.as_str()),
                vec![Some(laenge); listen.len()],
                "Breite {wunsch}"
            );
        }

        // 33 Eintraege: abgewiesen, mit Namen.
        let mut zu_viele: serde_json::Value = serde_json::from_str(&alt).unwrap();
        zu_viele["seqStimmeGainDb"] = serde_json::json!(vec![0.0; MAX_STIMMEN + 1]);
        let fehler = serde_json::from_value::<SeqKanalzug>(zu_viele)
            .unwrap_err()
            .to_string();
        assert!(fehler.contains("seqStimmeGainDb"), "{fehler}");
    }

    /// Die Spurbreite wächst mit der Stimmenzahl und schrumpft nicht von selbst;
    /// nur ein Weg, der den ganzen Spurstand neu schreibt, setzt sie neu — nie unter
    /// sechzehn, nie über 32.
    #[test]
    fn die_spurbreite_waechst_mit_den_stimmen_und_schrumpft_nur_auf_ansage() {
        let s = SeqSpiegel::neu();
        assert_eq!(s.seq_breite(), crate::audio::ALT_SPURBREITE);
        s.setze_seq_stimmen(12);
        assert_eq!(s.seq_breite(), 16, "unter sechzehn bleibt es bei sechzehn");
        s.setze_seq_stimmen(17);
        assert_eq!(s.seq_breite(), 17, "Spur 17 erweitert");
        s.setze_seq_stimmen(31);
        s.setze_seq_stimmen(8);
        assert_eq!(s.seq_breite(), 31, "zurueck auf acht: die Breite bleibt");
        s.setze_seq_stimmen(u8::MAX);
        assert_eq!(s.seq_stimmen(), MAX_STIMMEN as u8, "33 und mehr klemmen");
        assert_eq!(s.seq_breite(), MAX_STIMMEN);
        s.setze_seq_breite(0);
        s.setze_seq_stimmen(4);
        assert_eq!(
            s.seq_breite(),
            crate::audio::ALT_SPURBREITE,
            "neu gesetzt: nie unter der Altbreite"
        );
    }
}
