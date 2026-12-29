//! Zwei Wege laden dasselbe Dokument in einen Sequenzer: das Klangladen (`server/seq_klangladen.rs`, live) und der
//! Offline-Zwilling (`audio/mustervorhoeren.rs`, `bereite_stimmen`, für jeden Render des Sequenzers). Hier steht, was
//! beide brauchen: [`busse`] liest Effektpaar, Send A, Pan und das Feld `mix` für eine Spurfolge, und beide Wege senden
//! daraus dieselben Befehle ([`Busse::befehle`]).
//!
//! Spurwerte stehen im Dokument nach Spurkennung, nie nach Platz: Live ist eine Spur der Index unter den
//! Instrumentspuren des Besitzers, im Render ihr Index im Plan (nur Spuren mit Noten, nach Kennung sortiert).
//!
//! Nur Steuer- und Workerpfad, kein Callback.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{ObjectId, Project, SequencerState, Track, TrackContent};
use crate::audio::{MixBefehl, MixKennung, MixReturn, MixSpurwert, Stimme};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};

/// Die Tat `seqMix`: Züge, Rückwege, Pumpen und Summe in einem Schritt.
pub(crate) mod tat;

/// Die grösste Ducktiefe in dB Absenkung (`dsp::DUCK_TIEFE`, `DuckZiel::setze_tiefe_db`).
const DUCK_MAX_DB: f64 = 30.0;
/// Die kürzeste und die längste Pumplänge einer Spur.
const DUCK_LAENGE_MIN: f64 = 0.25;
const DUCK_LAENGE_MAX: f64 = 4.0;

/// Das Projektfeld `mix` eines Sequenzers. Fehlt es, ist der Mix aus.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqMix {
    /// Tafelregler nach Kennung, wie `seqMixRegler` sie nennt (`hall.*`, `delay.*`, `duck.attackMs` …, `hp.*`,
    /// `melinoe.*`, `weich.*`, `clubfilter.*` und die Summenkette). Ein fehlender steht auf seiner Vorgabe.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub regler: BTreeMap<String, f64>,
    /// Die Spur (Kennung), deren Anschlag den Ducker auslöst; fehlt sie, ist der Ducker aus.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duck_quelle: Option<ObjectId>,
    /// Ducktiefe der beiden Returns in dB Absenkung, 0 bis 30.
    #[serde(default)]
    pub duck_return_db: f64,
    /// Die Summenkette: an oder aus und ein Grundpreset.
    #[serde(default)]
    pub summe: SeqSumme,
    /// Je Spur (Kennung) ihr Zug: Sends in Raum, Delay und Glanz, Ducktiefe, Breite, Weite, Zugpegel, ob ihr die
    /// Rückwege weichen und ob sie am Clubfilter vorbeiläuft.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub spuren: BTreeMap<String, SeqMixSpur>,
}

/// Tafelregler, die ein Leser von Schemaversion 4 nicht kennt: Er weist daran das ganze Projekt ab. Ein neuer
/// Tafelregler gehört hierher.
const SEIT_VERSION_5: [&str; 1] = ["duck.velocity"];

impl SeqMix {
    /// Ob ein Leser von Schemaversion 4 diesen Mix ganz versteht.
    pub(crate) fn kennt_version_4(&self) -> bool {
        SEIT_VERSION_5
            .iter()
            .all(|kennung| !self.regler.contains_key(*kennung))
            && self.spuren.values().all(|s| ist_eins(&s.duck_laenge))
    }

    /// Ob ein Leser von Schemaversion 5 diesen Mix ganz versteht: Die Weite kennt er nicht und löschte sie beim nächsten
    /// Sichern.
    pub(crate) fn kennt_version_5(&self) -> bool {
        self.spuren.values().all(|s| ist_null(&s.weite))
    }
}

/// Die Summenkette im Projekt. Das Preset gilt vor den Einzelreglern aus [`SeqMix::regler`].
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqSumme {
    #[serde(default)]
    pub aktiv: bool,
    /// `sauber`, `dicht` oder `hart` (`audio::SUMME_PRESETS`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<String>,
    /// Die Fassung der Summe: fehlt das Feld oder steht 1 darin, liegt der Grundpegel 0,8 hinter der Kette; 2 setzt
    /// den Grundpegel vor die Kette und erkennt den True Peak feiner, damit die Decke am Ausgang gilt. Eine 1 wird
    /// nicht geschrieben.
    #[serde(default, skip_serializing_if = "fassung_ist_vorgabe")]
    pub fassung: Option<u8>,
}

/// Die Vorgabe der Fassung (fehlt oder 1) wird nicht geschrieben.
fn fassung_ist_vorgabe(fassung: &Option<u8>) -> bool {
    matches!(fassung, None | Some(1))
}

/// Die Fassungen der Summe.
const SUMME_FASSUNGEN: [u8; 2] = [1, 2];

/// Die gültige Fassung oder eine Absage mit Satz.
fn summe_fassung(summe: &SeqSumme) -> Result<u8, String> {
    match summe.fassung {
        None => Ok(1),
        Some(f) if SUMME_FASSUNGEN.contains(&f) => Ok(f),
        Some(f) => Err(format!(
            "Mix: unbekannte Fassung {f} der Summe; es gibt 1 (Vorgabe) und 2 (Grundpegel vor der Kette)"
        )),
    }
}

/// Die Mixwerte einer Spur. Was dazukam (`glanz`, `duckLaenge`, `breite`, `weite`, `pegelDb`, `fuehrt`, `vorbei`), steht nur
/// im Dokument, wenn es von der Vorgabe abweicht.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SeqMixSpur {
    /// Send in den Raum (Return B), 0 bis 1.
    #[serde(default)]
    pub raum: f64,
    /// Send in das Delay (Return C), 0 bis 1.
    #[serde(default)]
    pub delay: f64,
    /// Send in den Glanz, 0 bis 1.
    #[serde(default, skip_serializing_if = "ist_null")]
    pub glanz: f64,
    /// Ducktiefe dieser Spur in dB Absenkung, 0 bis 30.
    #[serde(default)]
    pub duck_db: f64,
    /// Wie lang sie pumpt: ein Faktor auf Halten und Loslassen der gemeinsamen Kurve, 0,25 bis 4.
    #[serde(default = "eins", skip_serializing_if = "ist_eins")]
    pub duck_laenge: f64,
    /// Breite des Stereobilds: 0 mono, 1 unberührt, 2 die doppelte Seite.
    #[serde(default = "eins", skip_serializing_if = "ist_eins")]
    pub breite: f64,
    /// Die Weite, 0 bis 1: Ein Klang, der auf beiden Seiten dasselbe spielt, bekommt eine Seite. In Mono ändert sie
    /// nichts.
    #[serde(default, skip_serializing_if = "ist_null")]
    pub weite: f64,
    /// Der Fader der Mixerseite in dB, −60 (still) bis +6: hinter Klang, Spurpegel, Fahrten und Ducker. Er gilt über
    /// alle Muster; der Pegel eines Musters und seine Bahnen bleiben, wie sie sind.
    #[serde(default, skip_serializing_if = "ist_null")]
    pub pegel_db: f64,
    /// Ob die Rückwege weichen, solange diese Spur klingt. Mehrere dürfen führen.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fuehrt: bool,
    /// Ob sie am Clubfilter vorbeiläuft. Fehlt es, entscheidet [`laeuft_vorbei`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vorbei: Option<bool>,
}

impl Default for SeqMixSpur {
    fn default() -> Self {
        Self {
            raum: 0.0,
            delay: 0.0,
            glanz: 0.0,
            duck_db: 0.0,
            duck_laenge: 1.0,
            breite: 1.0,
            weite: 0.0,
            pegel_db: 0.0,
            fuehrt: false,
            vorbei: None,
        }
    }
}

fn eins() -> f64 {
    1.0
}

fn ist_eins(wert: &f64) -> bool {
    *wert == 1.0
}

fn ist_null(wert: &f64) -> bool {
    *wert == 0.0
}

/// Ob eine Spur am Clubfilter vorbeiläuft, solange ihr Zug nichts anderes sagt: die Kick, also was so klingt, so heißt
/// (der Klick über der Kick gehört dazu) oder mit seinem Anschlag das Pumpen auslöst. Dieselbe Regel zeigt die
/// Oberfläche: `laeuftVorbei` in `ui/js/seq-mixer-modell.js`.
fn laeuft_vorbei(mix: &SeqMix, track: &Track) -> bool {
    let klang = match &track.content {
        TrackContent::Instrument { instrument } => instrument.name.as_str(),
        TrackContent::Audio | TrackContent::Automation => "",
    };
    matches!(klang, "kick" | "drumkick" | "vcokick")
        || track.name.to_lowercase().contains("kick")
        || mix.duck_quelle.as_ref() == Some(&track.id)
}

impl SeqMix {
    /// Ob diese Spur am Clubfilter vorbeiläuft: was ihr Zug sagt, sonst [`laeuft_vorbei`].
    pub(crate) fn vorbei(&self, track: &Track) -> bool {
        self.spuren
            .get(&track.id.0)
            .and_then(|w| w.vorbei)
            .unwrap_or_else(|| laeuft_vorbei(self, track))
    }
}

/// Prüft das Feld gegen die Tafeln und gegen die Spuren seines Sequenzers (`projekt/validation.rs`). Geprüft, nicht
/// geklemmt — wie `seqMixRegler`: Ein Wert ausserhalb ist ein Fehler mit Satz.
pub(crate) fn pruefe(mix: &SeqMix, spuren: &[ObjectId]) -> Result<(), String> {
    for (kennung, wert) in &mix.regler {
        let Some((MixKennung::Tafel(..), r)) = crate::audio::mix_kennung_aufloesen(kennung) else {
            return Err(format!("Mix: „{kennung}“ ist kein Tafelregler"));
        };
        if !wert.is_finite() || !(f64::from(r.min)..=f64::from(r.max)).contains(wert) {
            return Err(format!(
                "Mix: {kennung} = {wert} liegt ausserhalb {} bis {} {}",
                r.min, r.max, r.einheit
            ));
        }
    }
    let gehoert = |id: &str| spuren.iter().any(|s| s.0 == id);
    if let Some(quelle) = &mix.duck_quelle
        && !gehoert(&quelle.0)
    {
        return Err(format!(
            "Mix: die Duckquelle {} ist keine Spur dieses Sequenzers",
            quelle.0
        ));
    }
    bereich("duckReturnDb", mix.duck_return_db, DUCK_MAX_DB)?;
    if let Some(name) = &mix.summe.preset
        && !crate::audio::SUMME_PRESETS.contains(&name.as_str())
    {
        return Err(format!(
            "Mix: unbekanntes Summen-Preset {name}; es gibt sauber, dicht und hart"
        ));
    }
    summe_fassung(&mix.summe)?;
    for (id, spur) in &mix.spuren {
        if !gehoert(id) {
            return Err(format!("Mix: {id} ist keine Spur dieses Sequenzers"));
        }
        bereich("raum", spur.raum, 1.0)?;
        bereich("delay", spur.delay, 1.0)?;
        bereich("glanz", spur.glanz, 1.0)?;
        bereich("duckDb", spur.duck_db, DUCK_MAX_DB)?;
        bereich_von(
            "duckLaenge",
            spur.duck_laenge,
            DUCK_LAENGE_MIN,
            DUCK_LAENGE_MAX,
        )?;
        bereich("breite", spur.breite, f64::from(crate::audio::BREITE_MAX))?;
        bereich("weite", spur.weite, 1.0)?;
        bereich_von(
            "pegelDb",
            spur.pegel_db,
            f64::from(crate::audio::ZUG_MIN_DB),
            f64::from(crate::audio::ZUG_MAX_DB),
        )?;
    }
    Ok(())
}

fn bereich(name: &str, wert: f64, max: f64) -> Result<(), String> {
    bereich_von(name, wert, 0.0, max)
}

fn bereich_von(name: &str, wert: f64, min: f64, max: f64) -> Result<(), String> {
    if wert.is_finite() && (min..=max).contains(&wert) {
        Ok(())
    } else {
        Err(format!(
            "Mix: {name} = {wert} liegt ausserhalb {min} bis {max}"
        ))
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct Stimmbus {
    /// Send A in das Effektpaar: `channel.effectSend`.
    send_a: f32,
    /// Pan nach `schnitt::pan_gains`: `channel.pan`.
    pan: f32,
    /// Send B in den Raum, C in das Delay und D in den Glanz.
    raum: f32,
    delay: f32,
    glanz: f32,
    /// Ducktiefe in dB Absenkung und Pumplänge als Faktor.
    duck_db: f32,
    duck_laenge: f32,
    /// Breite des Stereobilds, Weite und Fader der Mixerseite in dB.
    breite: f32,
    weite: f32,
    zug_db: f32,
    /// Ob die Spur klingt: nicht stumm, und wenn irgendeine Spur des Besitzers Solo trägt, dann diese.
    tor: bool,
    /// Ob die Rückwege ihr weichen.
    fuehrt: bool,
    /// Ob sie am Clubfilter vorbeiläuft.
    vorbei: bool,
}

/// Alle Werte eines Zugs, wie ihn `MixMaske` an mehrere Spuren schickt.
const ZUGWERTE: [MixSpurwert; 12] = [
    MixSpurwert::Pan,
    MixSpurwert::Send(MixReturn::Raum),
    MixSpurwert::Send(MixReturn::Delay),
    MixSpurwert::DuckTiefe,
    MixSpurwert::DuckLaenge,
    MixSpurwert::Send(MixReturn::Glanz),
    MixSpurwert::Breite,
    MixSpurwert::Weite,
    MixSpurwert::Zug,
    MixSpurwert::Tor,
    MixSpurwert::Fuehrt,
    MixSpurwert::Vorbei,
];
/// Die acht hinteren stehen beim Klangladen als Maske; die vorderen vier (und Send A) gehen dort je Stimme.
const ZUGWERTE_ALS_MASKE: usize = 4;

impl Stimmbus {
    fn wert(&self, was: MixSpurwert) -> f32 {
        match was {
            MixSpurwert::Send(MixReturn::Raum) => self.raum,
            MixSpurwert::Send(MixReturn::Delay) => self.delay,
            MixSpurwert::Send(MixReturn::Glanz) => self.glanz,
            MixSpurwert::DuckTiefe => self.duck_db,
            MixSpurwert::DuckLaenge => self.duck_laenge,
            MixSpurwert::Pan => self.pan,
            MixSpurwert::Breite => self.breite,
            MixSpurwert::Weite => self.weite,
            MixSpurwert::Zug => self.zug_db,
            MixSpurwert::Tor => f32::from(u8::from(self.tor)),
            MixSpurwert::Fuehrt => f32::from(u8::from(self.fuehrt)),
            MixSpurwert::Vorbei => f32::from(u8::from(self.vorbei)),
        }
    }
}

/// Ein Maskenbefehl je verschiedenem Wert: 51 Spuren auf der Vorgabe sind einer, nicht 51.
fn masken(aus: &mut Vec<SeqBefehl>, was: MixSpurwert, werte: impl Iterator<Item = (usize, f32)>) {
    let mut gruppen: Vec<(u32, u64)> = Vec::new();
    for (stimme, wert) in werte {
        let Some(bit) = 1u64.checked_shl(stimme as u32) else {
            continue;
        };
        let bits = wert.to_bits();
        match gruppen.iter_mut().find(|(b, _)| *b == bits) {
            Some((_, maske)) => *maske |= bit,
            None => gruppen.push((bits, bit)),
        }
    }
    aus.extend(
        gruppen
            .into_iter()
            .map(|(bits, maske)| SeqBefehl::MixMaske {
                maske,
                was,
                wert: f32::from_bits(bits),
            }),
    );
}

/// Der Wert desselben Tafelreglers in einer anderen Liste.
fn reglerwert(liste: &[MixBefehl], gesucht: &MixBefehl) -> Option<f32> {
    let MixBefehl::Regler(baustein, index, _) = gesucht else {
        return None;
    };
    liste.iter().find_map(|r| match r {
        MixBefehl::Regler(b, i, wert) if b == baustein && i == index => Some(*wert),
        _ => None,
    })
}

/// Die Busse eines Sequenzers für eine Spurfolge: was beide Ladewege an den Sequenzer senden.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Busse {
    /// Das Effektpaar (Send A): Typ, Zeit in Beats, Länge, Höhen — aus `extensions.seqArbeitsplatz.kanalzug` über
    /// dieselbe Lesung wie das Klangladen, sonst die Vorgabe.
    effektpaar: (crate::server::EffektWahl, f64, f32, f32),
    /// Die Spuren der Folge: Nur solange sie auf ihren Plätzen stehen, lässt sich ein Stand gegen einen anderen
    /// vergleichen ([`Busse::unterschied`]).
    spuren: Vec<ObjectId>,
    /// Je Stimme der Folge ihr Stand, in derselben Reihenfolge.
    stimmen: Vec<Stimmbus>,
    /// Das Summen-Preset als Nummer in `SUMME_PRESETS`, vor den Reglern.
    summe_preset: Option<u8>,
    /// Die Tafelregler, aufgelöst, in Kennungsreihenfolge.
    regler: Vec<MixBefehl>,
    /// Die Stimme, deren Anschlag den Ducker auslöst. Trägt die Folge die Quelle nicht (ein Render nimmt nur Spuren
    /// mit Noten), schlägt sie dort auch nie an: dann aus.
    duck_quelle: Option<usize>,
    duck_return_db: f32,
    summe_aktiv: bool,
    /// Die Fassung der Summe, 1 oder 2.
    summe_fassung: u8,
}

/// Der eine Weg vom Dokument zu den Bussen des Sequenzers `state` für die Spuren `spuren` in ihrer Stimmenfolge.
/// Das Klangladen ruft ihn mit den Instrumentspuren des Besitzers, der Plan eines Renders mit seinen Spuren
/// (`projekt/planung/compiler.rs`). Das Projekt ist geprüft (`Project::validate`); was trotzdem nicht passt, ist eine
/// Absage mit Satz, nie ein stiller Ersatz.
pub(crate) fn busse(
    projekt: &Project,
    state: &SequencerState,
    besitzer: &[ObjectId],
    spuren: &[&Track],
) -> Result<Busse, String> {
    let effektpaar = crate::server::projekt_kanalzug(&projekt.extensions)?.effektpaar();
    let leer = SeqMix::default();
    let mix = state.mix.as_ref().unwrap_or(&leer);
    let vorgabe = SeqMixSpur::default();
    let solo = projekt
        .tracks
        .iter()
        .any(|t| t.enabled && t.channel.solo && besitzer.contains(&t.id));
    let stimmen = spuren
        .iter()
        .map(|t| {
            let w = mix.spuren.get(&t.id.0).unwrap_or(&vorgabe);
            Stimmbus {
                send_a: klemme(t.channel.effect_send, 1.0, 1.0),
                pan: klemme_pan(t.channel.pan),
                raum: klemme(w.raum, 1.0, 0.0),
                delay: klemme(w.delay, 1.0, 0.0),
                glanz: klemme(w.glanz, 1.0, 0.0),
                duck_db: klemme(w.duck_db, DUCK_MAX_DB, 0.0),
                duck_laenge: if w.duck_laenge.is_finite() {
                    w.duck_laenge.clamp(DUCK_LAENGE_MIN, DUCK_LAENGE_MAX) as f32
                } else {
                    1.0
                },
                breite: klemme(w.breite, f64::from(crate::audio::BREITE_MAX), 1.0),
                weite: klemme(w.weite, 1.0, 0.0),
                zug_db: if w.pegel_db.is_finite() {
                    (w.pegel_db as f32).clamp(crate::audio::ZUG_MIN_DB, crate::audio::ZUG_MAX_DB)
                } else {
                    0.0
                },
                tor: !t.channel.mute && (!solo || t.channel.solo),
                fuehrt: w.fuehrt,
                vorbei: mix.vorbei(t),
            }
        })
        .collect();
    let mut regler = Vec::with_capacity(mix.regler.len());
    for (kennung, wert) in &mix.regler {
        match crate::audio::mix_kennung_aufloesen(kennung) {
            Some((MixKennung::Tafel(baustein, index), r)) if wert.is_finite() => {
                regler.push(MixBefehl::Regler(
                    baustein,
                    index,
                    (*wert as f32).clamp(r.min, r.max),
                ));
            }
            _ => return Err(format!("Mix: „{kennung}“ ist kein Tafelregler")),
        }
    }
    let summe_preset = match &mix.summe.preset {
        None => None,
        Some(name) => Some(
            crate::audio::SUMME_PRESETS
                .iter()
                .position(|p| *p == name.as_str())
                .ok_or_else(|| format!("Mix: unbekanntes Summen-Preset {name}"))? as u8,
        ),
    };
    let duck_quelle = mix
        .duck_quelle
        .as_ref()
        .and_then(|id| spuren.iter().position(|t| &t.id == id));
    Ok(Busse {
        effektpaar,
        spuren: spuren.iter().map(|t| t.id.clone()).collect(),
        stimmen,
        summe_preset,
        regler,
        duck_quelle,
        duck_return_db: klemme(mix.duck_return_db, DUCK_MAX_DB, 0.0),
        summe_aktiv: mix.summe.aktiv,
        summe_fassung: summe_fassung(&mix.summe)?,
    })
}

/// Ein Wert in `0..=max`; nicht Endliches wird `vorgabe`.
fn klemme(wert: f64, max: f64, vorgabe: f32) -> f32 {
    if wert.is_finite() {
        wert.clamp(0.0, max) as f32
    } else {
        vorgabe
    }
}

fn klemme_pan(pan: f64) -> f32 {
    if pan.is_finite() {
        pan.clamp(-1.0, 1.0) as f32
    } else {
        0.0
    }
}

impl Busse {
    /// Die Befehle in der Reihenfolge, in der sie ankommen müssen: das Tempo (Delay und Release folgen ihm), das Effektpaar, die
    /// Grundstellung des Mix, Summen-Preset und Tafelregler, je Stimme Send A, Pan, Raum, Delay und Ducktiefe, für alle Stimmen
    /// Pumplänge, Glanz, Breite, Weite, Zugpegel, Tor, Führung und der Weg am Clubfilter vorbei, für die Plätze hinter der
    /// letzten Spur die Mitte, zuletzt Duckquelle, Returntiefe, die Fassung der Summe und die Summenkette an oder aus.
    pub(crate) fn seq_befehle(&self, bpm: f64) -> Vec<SeqBefehl> {
        let (typ, beats, laenge, daempfung) = self.effektpaar;
        let (typ, zeit_s, laenge, daempfung) =
            crate::server::seq_fx_werte(typ, beats, laenge, daempfung, bpm);
        let mut aus = Vec::with_capacity(8 + self.regler.len() + 6 * self.stimmen.len());
        aus.push(SeqBefehl::Bpm(bpm));
        aus.push(SeqBefehl::StimmenFx {
            typ,
            zeit_s,
            laenge,
            daempfung,
        });
        aus.push(SeqBefehl::Mix(MixBefehl::Grundstellung));
        if let Some(nummer) = self.summe_preset {
            aus.push(SeqBefehl::Mix(MixBefehl::SummePreset(nummer)));
        }
        aus.extend(self.regler.iter().map(|&b| SeqBefehl::Mix(b)));
        for (i, s) in self.stimmen.iter().enumerate() {
            let stimme = Stimme::von_index(i);
            aus.push(SeqBefehl::StimmeSend(stimme, s.send_a));
            aus.push(SeqBefehl::Mix(MixBefehl::Pan(stimme, s.pan)));
            aus.push(SeqBefehl::Mix(MixBefehl::Send(
                MixReturn::Raum,
                stimme,
                s.raum,
            )));
            aus.push(SeqBefehl::Mix(MixBefehl::Send(
                MixReturn::Delay,
                stimme,
                s.delay,
            )));
            aus.push(SeqBefehl::Mix(MixBefehl::DuckTiefe(
                Some(stimme),
                s.duck_db,
            )));
        }
        for &was in &ZUGWERTE[ZUGWERTE_ALS_MASKE..] {
            masken(
                &mut aus,
                was,
                self.stimmen
                    .iter()
                    .enumerate()
                    .map(|(i, s)| (i, s.wert(was))),
            );
        }
        // Hinter der letzten Spur gilt die Vorgabe. Geht eine Stimme, behält ihr Platz sein Stereobild, falls dieselbe
        // Spur zurückkommt; nach einem anderen Stück bekäme eine neue Spur sonst die Weite der Hat, die eben noch dort
        // saß.
        for (was, vorgabe) in [
            (MixSpurwert::Pan, 0.0),
            (MixSpurwert::Breite, 1.0),
            (MixSpurwert::Weite, 0.0),
        ] {
            let dahinter = self.stimmen.len()..crate::audio::MAX_STIMMEN;
            masken(&mut aus, was, dahinter.map(|i| (i, vorgabe)));
        }
        aus.push(SeqBefehl::Mix(MixBefehl::DuckQuelle(
            self.duck_quelle.map(Stimme::von_index),
        )));
        aus.push(SeqBefehl::Mix(MixBefehl::DuckTiefe(
            None,
            self.duck_return_db,
        )));
        // Die Fassung steht immer ausdrücklich da, auch die 1: Der Live-Sequenzer lebt weiter, und ein voriges
        // Projekt in Fassung 2 darf nicht stehen bleiben. Vor `SummeAktiv`, damit eine einschaltende Kette schon
        // mit ihrem Detektor warm rechnet.
        aus.push(SeqBefehl::Mix(MixBefehl::SummeFassung(self.summe_fassung)));
        aus.push(SeqBefehl::Mix(MixBefehl::SummeAktiv(self.summe_aktiv)));
        aus
    }

    /// Was sich gegen den Stand `alt` geändert hat.
    pub(crate) fn unterschied(&self, alt: &Busse) -> Option<Vec<SeqBefehl>> {
        if self.spuren != alt.spuren || self.stimmen.len() != alt.stimmen.len() {
            return None;
        }
        let mut aus = Vec::new();
        // Die Summenkette: Ein anderes Preset oder ein weggefallener Regler stellt sie ganz neu.
        let summe_neu = self.summe_preset != alt.summe_preset
            || alt
                .regler
                .iter()
                .any(|r| r.ist_summenregler() && reglerwert(&self.regler, r).is_none());
        if summe_neu {
            match self.summe_preset {
                Some(nummer) => aus.push(SeqBefehl::Mix(MixBefehl::SummePreset(nummer))),
                None => aus.extend(crate::audio::mix_summe_vorgaben().map(SeqBefehl::Mix)),
            }
        }
        aus.extend(
            alt.regler
                .iter()
                .filter(|r| !r.ist_summenregler() && reglerwert(&self.regler, r).is_none())
                .filter_map(MixBefehl::auf_vorgabe)
                .map(SeqBefehl::Mix),
        );
        aus.extend(
            self.regler
                .iter()
                .filter(|r| {
                    (summe_neu && r.ist_summenregler())
                        || reglerwert(&alt.regler, r) != reglerwert(&self.regler, r)
                })
                .map(|&r| SeqBefehl::Mix(r)),
        );
        for (i, (neu, vorher)) in self.stimmen.iter().zip(&alt.stimmen).enumerate() {
            if neu.send_a != vorher.send_a {
                aus.push(SeqBefehl::StimmeSend(Stimme::von_index(i), neu.send_a));
            }
        }
        for was in ZUGWERTE {
            masken(
                &mut aus,
                was,
                self.stimmen
                    .iter()
                    .zip(&alt.stimmen)
                    .enumerate()
                    .filter(|(_, (neu, vorher))| neu.wert(was) != vorher.wert(was))
                    .map(|(i, (neu, _))| (i, neu.wert(was))),
            );
        }
        if self.duck_quelle != alt.duck_quelle {
            aus.push(SeqBefehl::Mix(MixBefehl::DuckQuelle(
                self.duck_quelle.map(Stimme::von_index),
            )));
        }
        if self.duck_return_db != alt.duck_return_db {
            aus.push(SeqBefehl::Mix(MixBefehl::DuckTiefe(
                None,
                self.duck_return_db,
            )));
        }
        if self.summe_fassung != alt.summe_fassung {
            aus.push(SeqBefehl::Mix(MixBefehl::SummeFassung(self.summe_fassung)));
        }
        if self.summe_aktiv != alt.summe_aktiv {
            aus.push(SeqBefehl::Mix(MixBefehl::SummeAktiv(self.summe_aktiv)));
        }
        Some(aus)
    }

    /// Derselbe Stand mit dem Effektpaar von `alt`: was nach [`Self::unterschied`] wirklich klingt.
    pub(crate) fn mit_effektpaar_von(mut self, alt: &Busse) -> Self {
        self.effektpaar = alt.effektpaar;
        self
    }

    /// Send A je Stimme, für den Mischungsspiegel des Studios.
    pub(crate) fn sends_a(&self) -> impl Iterator<Item = f32> + '_ {
        self.stimmen.iter().map(|s| s.send_a)
    }

    /// Welche Rückwege in dieser Folge etwas bekommen, in der Reihenfolge ihrer Stems: Effektpaar, Raum, Delay,
    /// Glanz. Eine stumme Spur sendet nichts.
    pub(crate) fn rueckwege(&self) -> [bool; crate::audio::MIX_RUECKWEGE] {
        let einer =
            |send: fn(&Stimmbus) -> f32| self.stimmen.iter().any(|s| s.tor && send(s) > 0.0);
        [
            einer(|s| s.send_a),
            einer(|s| s.raum),
            einer(|s| s.delay),
            einer(|s| s.glanz),
        ]
    }

    /// Dieselben Befehle an eine Adresse.
    pub(crate) fn befehle(&self, adresse: Seqadresse, bpm: f64) -> Vec<AudioBefehl> {
        self.seq_befehle(bpm)
            .into_iter()
            .map(|b| b.an(adresse))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spuren() -> Vec<ObjectId> {
        vec![ObjectId("kick".into()), ObjectId("bass".into())]
    }

    /// Die Prüfung nimmt ein gutes Feld an und weist jede Art Fehler mit Satz ab. Kontrolle: Das gute Feld geht
    /// durch — ein Prüfer, der alles abweist, fiele hier auf.
    #[test]
    fn das_feld_wird_gegen_tafeln_und_spuren_geprueft() {
        let gut = SeqMix {
            regler: BTreeMap::from([("hall.decaySeconds".to_string(), 1.6)]),
            duck_quelle: Some(ObjectId("kick".into())),
            duck_return_db: 6.0,
            summe: SeqSumme {
                aktiv: true,
                preset: Some("sauber".into()),
                fassung: None,
            },
            spuren: BTreeMap::from([(
                "bass".to_string(),
                SeqMixSpur {
                    raum: 0.2,
                    delay: 0.1,
                    duck_db: 8.0,
                    ..SeqMixSpur::default()
                },
            )]),
        };
        assert_eq!(pruefe(&gut, &spuren()), Ok(()));
        let fehler = |aendere: fn(&mut SeqMix)| {
            let mut m = gut.clone();
            aendere(&mut m);
            pruefe(&m, &spuren()).expect_err("muss abweisen")
        };
        assert!(
            fehler(|m| {
                m.regler.insert("gibts.nicht".into(), 1.0);
            })
            .contains("kein Tafelregler")
        );
        assert!(
            fehler(|m| {
                m.regler.insert("send.raum".into(), 0.5);
            })
            .contains("kein Tafelregler")
        );
        assert!(
            fehler(|m| {
                m.regler.insert("hall.decaySeconds".into(), 1.0e6);
            })
            .contains("ausserhalb")
        );
        assert!(fehler(|m| m.duck_quelle = Some(ObjectId("fremd".into()))).contains("Duckquelle"));
        assert!(fehler(|m| m.summe.preset = Some("laut".into())).contains("Summen-Preset"));
        assert!(fehler(|m| m.summe.fassung = Some(3)).contains("Fassung"));
        assert!(fehler(|m| m.summe.fassung = Some(0)).contains("Fassung"));
        for f in [1, 2] {
            let mut m = gut.clone();
            m.summe.fassung = Some(f);
            assert_eq!(pruefe(&m, &spuren()), Ok(()), "Fassung {f} gilt");
        }
        assert!(fehler(|m| m.duck_return_db = 31.0).contains("duckReturnDb"));
        assert!(
            fehler(|m| {
                m.spuren.insert("fremd".into(), SeqMixSpur::default());
            })
            .contains("keine Spur")
        );
        assert!(
            fehler(|m| {
                m.spuren.get_mut("bass").unwrap().raum = 1.5;
            })
            .contains("raum")
        );
        for (name, falsch) in [
            ("glanz", (|s| s.glanz = 1.1) as fn(&mut SeqMixSpur)),
            ("duckLaenge", |s| s.duck_laenge = 0.2),
            ("duckLaenge", |s| s.duck_laenge = 4.1),
            ("breite", |s| s.breite = 2.5),
            ("weite", |s| s.weite = 1.1),
            ("pegelDb", |s| s.pegel_db = 7.0),
            ("pegelDb", |s| s.pegel_db = f64::NAN),
        ] {
            let mut m = gut.clone();
            falsch(m.spuren.get_mut("bass").unwrap());
            let satz = pruefe(&m, &spuren()).expect_err("muss abweisen");
            assert!(satz.contains(name), "{satz}");
        }
        let mut rand = gut.clone();
        *rand.spuren.get_mut("bass").unwrap() = SeqMixSpur {
            glanz: 1.0,
            breite: 2.0,
            weite: 1.0,
            pegel_db: -60.0,
            ..SeqMixSpur::default()
        };
        assert_eq!(pruefe(&rand, &spuren()), Ok(()));
    }

    /// Die neuen Spurwerte stehen nur im Dokument, wenn sie von der Vorgabe abweichen. Kontrolle:
    /// Gestellte Werte stehen da und gehen hin und zurück.
    #[test]
    fn glanz_breite_und_pegel_stehen_nur_wenn_gestellt() {
        let gestern = r#"{"raum":0.2,"delay":0.1,"duckDb":8.0}"#;
        let s: SeqMixSpur = serde_json::from_str(gestern).unwrap();
        assert_eq!((s.glanz, s.breite, s.pegel_db), (0.0, 1.0, 0.0));
        assert_eq!(s.weite, 0.0, "ein Stück ohne das Feld klingt unverändert");
        assert!(!s.fuehrt, "niemand führt von selbst");
        assert_eq!(serde_json::to_string(&s).unwrap(), gestern);
        assert_eq!(s.duck_laenge, 1.0, "die gemeinsame Kurve");
        let neu = SeqMixSpur {
            glanz: 0.4,
            duck_laenge: 1.8,
            breite: 1.5,
            weite: 0.4,
            pegel_db: -3.0,
            fuehrt: true,
            vorbei: Some(false),
            ..s
        };
        let text = serde_json::to_string(&neu).unwrap();
        for feld in [
            "glanz",
            "duckLaenge",
            "breite",
            "weite",
            "pegelDb",
            "fuehrt",
            "vorbei",
        ] {
            assert!(text.contains(feld), "Kontrolle {feld}: {text}");
        }
        assert_eq!(serde_json::from_str::<SeqMixSpur>(&text).unwrap(), neu);
    }

    /// Ein Projekt mit vier Spuren und einem Mix, dazu seine Busse.
    fn busse_von(aendere: impl Fn(&mut Project, &mut SeqMix)) -> Busse {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "seqmix-unterschied",
        )
        .unwrap();
        let ids = p.global_sequencer.as_ref().unwrap().track_ids.clone();
        let mut mix = SeqMix {
            regler: BTreeMap::from([
                ("hall.decaySeconds".to_string(), 2.0),
                ("duck.releaseMs".to_string(), 150.0),
            ]),
            duck_quelle: Some(ids[0].clone()),
            summe: SeqSumme {
                aktiv: true,
                preset: Some("sauber".into()),
                fassung: None,
            },
            ..SeqMix::default()
        };
        aendere(&mut p, &mut mix);
        p.global_sequencer.as_mut().unwrap().state.mix = Some(mix);
        p.validate().expect("gültig");
        let seq = p.global_sequencer.as_ref().unwrap();
        let spuren: Vec<&Track> = ids
            .iter()
            .map(|id| p.tracks.iter().find(|t| &t.id == id).unwrap())
            .collect();
        busse(&p, &seq.state, &seq.track_ids, &spuren).unwrap()
    }

    /// Ohne Änderung nichts; ein Fader an zwei Spuren ist ein Maskenbefehl; ein weggenommener Regler geht auf
    /// seine Vorgabe, der Release des Duckers zurück ans Tempo; ein anderes Summen-Preset stellt die Kette neu.
    #[test]
    fn der_unterschied_schickt_nur_was_sich_geaendert_hat() {
        let alt = busse_von(|_, _| {});
        assert!(busse_von(|_, _| {}).unterschied(&alt).unwrap().is_empty());
        let kennung =
            |p: &Project, i: usize| p.global_sequencer.as_ref().unwrap().track_ids[i].0.clone();
        let zug = SeqMixSpur {
            pegel_db: -6.0,
            ..SeqMixSpur::default()
        };
        let neu = busse_von(|p, m| {
            m.spuren.insert(kennung(p, 0), zug.clone());
            m.spuren.insert(kennung(p, 2), zug.clone());
        });
        let b = neu.unterschied(&alt).unwrap();
        assert!(
            matches!(
                b.as_slice(),
                [SeqBefehl::MixMaske { maske: 0b101, was: MixSpurwert::Zug, wert }] if *wert == -6.0
            ),
            "{b:?}"
        );
        let b = busse_von(|p, m| {
            m.spuren.insert(
                kennung(p, 3),
                SeqMixSpur {
                    duck_laenge: 0.5,
                    ..SeqMixSpur::default()
                },
            );
        })
        .unterschied(&alt)
        .unwrap();
        assert!(
            matches!(
                b.as_slice(),
                [SeqBefehl::MixMaske { maske: 0b1000, was: MixSpurwert::DuckLaenge, wert }] if *wert == 0.5
            ),
            "{b:?}"
        );
        let b = busse_von(|_, m| {
            m.regler.clear();
        })
        .unterschied(&alt)
        .unwrap();
        assert_eq!(b.len(), 2, "{b:?}");
        assert!(
            b.iter()
                .any(|x| matches!(x, SeqBefehl::Mix(MixBefehl::ReleaseFolgtTempo)))
        );
        assert!(
            b.iter()
                .any(|x| matches!(x, SeqBefehl::Mix(MixBefehl::Regler(_, _, w)) if *w == 1.6)),
            "Halldauer auf der Vorgabe: {b:?}"
        );
        let b = busse_von(|_, m| m.summe.preset = Some("hart".into()))
            .unterschied(&alt)
            .unwrap();
        assert!(
            matches!(b.as_slice(), [SeqBefehl::Mix(MixBefehl::SummePreset(2))]),
            "{b:?}"
        );
        let b = busse_von(|_, m| m.summe.preset = None)
            .unterschied(&alt)
            .unwrap();
        assert_eq!(b.len(), crate::audio::mix_summe_vorgaben().count());
        let mut fremd = busse_von(|_, _| {});
        fremd.spuren.swap(0, 1);
        assert!(fremd.unterschied(&alt).is_none(), "Kontrolle: umgeordnet");
    }

    /// Stumm und Solo sind ein Tor. Solo gilt über alle Spuren des Besitzers, auch wenn die Folge die Solospur
    /// nicht trägt (ein Render ohne Noten auf ihr). Kontrolle: Ohne beides stehen alle offen.
    #[test]
    fn stumm_und_solo_schliessen_das_tor() {
        let tore = |b: &Busse| b.stimmen.iter().map(|s| s.tor).collect::<Vec<_>>();
        assert_eq!(tore(&busse_von(|_, _| {})), vec![true; 4]);
        let stumm = busse_von(|p, _| p.tracks[1].channel.mute = true);
        assert_eq!(tore(&stumm), vec![true, false, true, true]);
        let solo = busse_von(|p, _| p.tracks[2].channel.solo = true);
        assert_eq!(tore(&solo), vec![false, false, true, false]);
        // Eine Folge ohne die Solospur.
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "seqmix-solo",
        )
        .unwrap();
        p.tracks[2].channel.solo = true;
        let seq = p.global_sequencer.as_ref().unwrap();
        let folge = [&p.tracks[0], &p.tracks[3]];
        let b = busse(&p, &seq.state, &seq.track_ids, &folge).unwrap();
        assert_eq!(tore(&b), vec![false, false]);
        // Kontrolle: gehörte die Solospur einem anderen Sequenzer, klängen beide.
        let b = busse(&p, &seq.state, &[seq.track_ids[0].clone()], &folge).unwrap();
        assert_eq!(tore(&b), vec![true, true]);
    }

    /// Die Kick läuft von selbst am Clubfilter vorbei: was so klingt, so heißt oder das Pumpen auslöst. Sagt der
    /// Zug etwas anderes, gilt der Zug.
    #[test]
    fn die_kick_laeuft_von_selbst_am_clubfilter_vorbei() {
        let vorbei = |b: &Busse| b.stimmen.iter().map(|s| s.vorbei).collect::<Vec<_>>();
        let kennung =
            |p: &Project, i: usize| p.global_sequencer.as_ref().unwrap().track_ids[i].clone();
        assert_eq!(
            vorbei(&busse_von(|_, m| m.duck_quelle = None)),
            [true, false, false, false],
            "nach dem Klang"
        );
        assert_eq!(
            vorbei(&busse_von(|p, _| p.tracks[1].name = "KICK Klick".into())),
            [true, true, false, false],
            "nach dem Namen"
        );
        assert_eq!(
            vorbei(&busse_von(|p, m| m.duck_quelle = Some(kennung(p, 3)))),
            [true, false, false, true],
            "nach dem Auslöser des Pumpens"
        );
        let zug = |vorbei: bool| SeqMixSpur {
            vorbei: Some(vorbei),
            ..SeqMixSpur::default()
        };
        assert_eq!(
            vorbei(&busse_von(|p, m| {
                m.spuren.insert(kennung(p, 0).0, zug(false));
                m.spuren.insert(kennung(p, 2).0, zug(true));
            })),
            [false, false, true, false],
            "nach dem Zug"
        );
    }

    /// Ein Projekt ohne Feld liest sich als `None` und schreibt sich ohne Feld. Ein Feld geht hin und zurück.
    #[test]
    fn ohne_feld_bleibt_das_dokument_wie_es_war() {
        let p = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "seqmix-ohne",
        )
        .unwrap();
        // Nur am Sequenzerzustand fragen: Effekte tragen ein eigenes Feld `mix`.
        let wert = serde_json::to_value(&p).unwrap();
        let zustand = &wert["globalSequencer"]["state"];
        assert!(
            zustand.is_object(),
            "Sequenzerzustand im Dokument: {zustand}"
        );
        assert!(zustand.get("mix").is_none(), "kein Feld, wo keines war");
        let mut q = p;
        let mix = SeqMix {
            summe: SeqSumme {
                aktiv: true,
                preset: None,
                fassung: None,
            },
            ..SeqMix::default()
        };
        q.global_sequencer.as_mut().unwrap().state.mix = Some(mix.clone());
        // Kontrolle: dieselbe Frage findet ein gesetztes Feld.
        let mit = serde_json::to_value(&q).unwrap();
        assert!(
            mit["globalSequencer"]["state"].get("mix").is_some(),
            "Kontrolle: das gesetzte Feld steht am Sequenzerzustand"
        );
        let zurueck: Project = serde_json::from_str(&serde_json::to_string(&q).unwrap()).unwrap();
        assert_eq!(
            zurueck.global_sequencer.unwrap().state.mix,
            Some(mix),
            "das Feld geht hin und zurück"
        );
    }

    /// Die Busse senden die Fassung immer ausdrücklich, unmittelbar vor `SummeAktiv`. Kontrolle: Mit Fassung 2
    /// steht `fassung` im JSON und `SummeFassung(2)` in den Befehlen; dieselbe Frage fände also ein falsches
    /// Schreiben.
    #[test]
    fn die_fassung_der_summe_ist_ein_opt_in() {
        let mut summe = SeqSumme {
            aktiv: true,
            preset: Some("dicht".into()),
            fassung: Some(1),
        };
        let json = serde_json::to_value(&summe).unwrap();
        assert!(
            json.get("fassung").is_none(),
            "die 1 wird nicht geschrieben: {json}"
        );
        summe.fassung = None;
        assert_eq!(
            serde_json::to_value(&summe).unwrap(),
            json,
            "fehlend und 1 schreiben dasselbe"
        );
        summe.fassung = Some(2);
        let json2 = serde_json::to_value(&summe).unwrap();
        assert_eq!(json2["fassung"], 2, "Kontrolle: die 2 steht im Dokument");
        let zurueck: SeqSumme = serde_json::from_value(json2).unwrap();
        assert_eq!(zurueck.fassung, Some(2));
        let alt: SeqSumme = serde_json::from_str(r#"{"aktiv":true,"preset":"dicht"}"#).unwrap();
        assert_eq!(
            alt.fassung, None,
            "ein Dokument ohne das Feld liest sich ohne Fassung"
        );

        // Die Befehle: eine Projektdatei ohne Spuren genügt, die Fassung hängt an keiner Spur.
        let p = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "seqmix-fassung",
        )
        .unwrap();
        let befehle = |fassung: Option<u8>| {
            let mut state = p.global_sequencer.as_ref().unwrap().state.clone();
            state.mix = Some(SeqMix {
                summe: SeqSumme {
                    aktiv: true,
                    preset: None,
                    fassung,
                },
                ..SeqMix::default()
            });
            busse(&p, &state, &[], &[]).unwrap().seq_befehle(120.0)
        };
        for (fassung, erwartet) in [(None, 1u8), (Some(1), 1), (Some(2), 2)] {
            let b = befehle(fassung);
            let n = b.len();
            assert!(
                matches!(b[n - 2], SeqBefehl::Mix(MixBefehl::SummeFassung(f)) if f == erwartet),
                "{fassung:?}: vorletzter Befehl {:?}",
                b[n - 2]
            );
            assert!(matches!(
                b[n - 1],
                SeqBefehl::Mix(MixBefehl::SummeAktiv(true))
            ));
        }
        let mut state = p.global_sequencer.as_ref().unwrap().state.clone();
        state.mix = Some(SeqMix {
            summe: SeqSumme {
                aktiv: true,
                preset: None,
                fassung: Some(7),
            },
            ..SeqMix::default()
        });
        assert!(
            busse(&p, &state, &[], &[]).unwrap_err().contains("Fassung"),
            "eine unbekannte Fassung ist eine Absage mit Satz, kein stiller Ersatz"
        );
    }
}
