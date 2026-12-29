//! Vorbereitete serielle Inserts, im Callback nur rechnen und Besitz tauschen. Aufbau und Freigabe liegen im
//! Steuerpfad.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use super::arrangementkanal::{KanonischerKanal, Wandel, laege_offen};
use crate::projekt::{ChannelSettings, Effect};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(tag = "art", rename_all = "camelCase", deny_unknown_fields)]
pub enum EffektZiel {
    Deck {
        deck: crate::deck::DeckId,
    },
    Stimme {
        #[serde(rename = "seqDeck")]
        seq_deck: Option<crate::deck::DeckId>,
        stimme: u8,
    },
}

impl EffektZiel {
    pub fn adresse(self) -> Option<crate::commands::Seqadresse> {
        match self {
            Self::Deck { .. } => None,
            Self::Stimme { seq_deck, .. } => Some(seq_deck.map_or(
                crate::commands::Seqadresse::Global,
                crate::commands::Seqadresse::Deck,
            )),
        }
    }
}

pub const MAX_KANAL_EFFEKTE: usize = 8;
pub const MAX_LIVE_EFFEKTE: usize = 32;

#[derive(Debug, Default)]
pub struct EffektQuittung {
    pub revision: AtomicU64,
    pub stream: AtomicU64,
}

/// Was die Live-Ansicht von einer Kette zeigt: den Pegel am Eingang und hinter jedem Effekt. Jeder Platz nennt die
/// Kennung seines Effekts.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kette {
    /// Spitze am Eingang, linear; NaN: Die Spur hat keine Kette.
    pub ein: f32,
    pub plaetze: [Kettenplatz; MAX_KANAL_EFFEKTE],
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kettenplatz {
    /// Die Kurzform der Kennung ([`effekt_kurz`]); 0: Der Platz ist leer.
    pub kurz: u32,
    /// Spitze hinter dem Effekt, linear.
    pub pegel: f32,
    /// Was er in diesem Augenblick rechnet (`KanonischerKanal::beschreibe`); NaN: Er nennt nichts.
    pub jetzt: f32,
}

impl Kette {
    pub const KEINE: Self = Self {
        ein: f32::NAN,
        plaetze: [Kettenplatz {
            kurz: 0,
            pegel: 0.0,
            jetzt: f32::NAN,
        }; MAX_KANAL_EFFEKTE],
    };

    /// Der nächste Block: Was er rechnet, gilt; eine höhere Spitze davor bleibt, solange derselbe Effekt dort steht.
    pub fn nimm(&mut self, neu: &Self) {
        let davor = std::mem::replace(self, *neu);
        if neu.ein.is_nan() {
            return;
        }
        self.ein = self.ein.max(davor.ein);
        for (platz, alt) in self.plaetze.iter_mut().zip(&davor.plaetze) {
            if platz.kurz == alt.kurz {
                platz.pegel = platz.pegel.max(alt.pegel);
            }
        }
    }

    /// Ein Bild ist hinaus: Die Spitzen zählen von hier an neu.
    pub fn beginne(&mut self) {
        if !self.ein.is_nan() {
            self.ein = 0.0;
        }
        for platz in &mut self.plaetze {
            platz.pegel = 0.0;
        }
    }
}

type Spitzen = [f32; MAX_KANAL_EFFEKTE + 1];

/// Ein fertiger Kanal ohne eigene EQ-, Filter- oder Faderänderung.
pub struct Effektfolge {
    kanal: KanonischerKanal,
    /// Der Übergang von der Kette davor und was aus ihr noch ausklingt.
    wandel: Wandel,
    /// Nur geführt, solange eine Live-Ansicht der Spur zusieht.
    spitzen: Spitzen,
    revision: u64,
    angewendet: Arc<EffektQuittung>,
    stream: u64,
}

impl std::fmt::Debug for Effektfolge {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Effektfolge")
            .field("revision", &self.revision)
            .finish_non_exhaustive()
    }
}

impl Effektfolge {
    /// Nur Steuer-/Renderpfad: prüft und reserviert vor der Ringübergabe.
    pub fn vorbereiten(
        effekte: &[Effect],
        rate: u32,
        bpm: f64,
        revision: u64,
        angewendet: Arc<EffektQuittung>,
    ) -> Result<Box<Self>, String> {
        pruefe(effekte)?;
        if !(8_000..=192_000).contains(&rate) || !bpm.is_finite() || !(20.0..=300.0).contains(&bpm)
        {
            return Err("Effektfolge braucht 8 bis 192 kHz und 20 bis 300 BPM".into());
        }
        let channel = ChannelSettings {
            effects: effekte.to_vec(),
            ..ChannelSettings::default()
        };
        Ok(Box::new(Self {
            kanal: KanonischerKanal::neu(&channel, rate, bpm)?,
            wandel: Wandel::neu(rate),
            spitzen: Spitzen::default(),
            revision,
            angewendet,
            stream: 0,
        }))
    }

    /// Der Callback bindet die Quittung an seinen tatsächlichen Stream.
    pub(crate) fn stream(&mut self, stream: u64) {
        self.stream = stream;
    }
}

/// Geschlossener Livevertrag. Historische Schnittdateien werden dadurch nicht migriert.
pub fn pruefe(effekte: &[Effect]) -> Result<(), String> {
    if effekte.len() > MAX_KANAL_EFFEKTE {
        return Err("Ein Livekanal trägt höchstens acht Effekte".into());
    }
    for (index, e) in effekte.iter().enumerate() {
        if e.id.0.is_empty()
            || e.id.0.len() > 128
            || e.id.0.chars().any(char::is_control)
            || effekte[..index].iter().any(|alt| alt.id == e.id)
        {
            return Err("Effekte brauchen eindeutige, stabile Kennungen".into());
        }
        if !(0.0..=1.0).contains(&e.mix)
            || !(0.0..=8.0).contains(&e.beats)
            || !(0.0..=1.0).contains(&e.damping)
            || !(0.0..=if e.kind == crate::projekt::EffectKind::Echo {
                0.99
            } else {
                1.0
            })
                .contains(&e.length)
        {
            return Err(
                "Ungültige Mischung, Echozeit, Rückkopplung, Raumgröße oder Dämpfung".into(),
            );
        }
        if !e.kind.ist_vollsignal_insert() && !e.parameters.is_empty() {
            return Err("Echo und Hall tragen keine zusätzlichen Parameter".into());
        }
        if e.kind.ist_vollsignal_insert() && (e.beats != 1.0 || e.length != 0.5 || e.damping != 0.5)
        {
            return Err("Vollsignal-Inserts brauchen die neutralen Metadaten beats=1, length=0,5, damping=0,5".into());
        }
        crate::projekt::effekt_parameter::pruefe_effekt_parameter(e)?;
    }
    Ok(())
}

/// Ein klingendes Echo (eingeschaltet, nicht umgangen, Mix über null) braucht `0 < beats · 60 / bpm ≤ 2 s`. [`pruefe`]
/// kennt das Tempo nicht; diese Prüfung steht darum an den zwei Stellen, die eine neue Folge mit ihrem Tempo
/// annehmen (Live-Bearbeitung und Klangladen, `server/effektfolgen.rs`).
///
/// Nicht in [`Effektfolge::vorbereiten`]: Der Gerätewechsel baut dort die schon angenommenen Folgen für den neuen
/// Stream neu und lässt eine Folge, deren Bau scheitert, fallen (`geraetewechsel.rs`).
pub fn pruefe_echozeit(effekte: &[Effect], bpm: f64) -> Result<(), String> {
    if !bpm.is_finite() || bpm <= 0.0 {
        return Err("Die Echozeit braucht ein Tempo über null".into());
    }
    for e in effekte.iter().filter(|e| {
        e.kind == crate::projekt::EffectKind::Echo && e.enabled && !e.bypassed && e.mix > 0.0
    }) {
        let sekunden = e.beats * 60.0 / bpm;
        if !(e.beats > 0.0 && sekunden <= super::dsp::ECHO_MAX_SEKUNDEN) {
            return Err(format!(
                "Echo {}: {} Beats bei {bpm:.1} BPM sind {sekunden:.2} s; erlaubt sind mehr als 0 und höchstens {} s",
                e.id.0,
                e.beats,
                super::dsp::ECHO_MAX_SEKUNDEN
            ));
        }
    }
    Ok(())
}

/// Was ein Live-Wert stellen kann: die Kennung eines Parameters ist sein Platz in dieser Tafel, und nur diese Zahl
/// reist durch den Ring ([`crate::commands::AudioBefehl::EffektParam`]). Alles andere — Art, Reihenfolge, Ein/Aus,
/// Umgehen, Filterart, Sidechain — ist Struktur und geht über den Umbau mit Blende.
///
/// Die ersten 33 gehören den älteren Arten; dahinter stehen von selbst die Regler der Spureffekte aus ihren Tafeln
/// ([`crate::projekt::spurtafeln`]), jeder Name einmal.
pub const EFFEKT_LIVE_PARAMETER: [&str; LIVE_ANZAHL] = {
    let alle = live_namen().0;
    let mut namen = [""; LIVE_ANZAHL];
    let mut i = 0;
    while i < LIVE_ANZAHL {
        namen[i] = alle[i];
        i += 1;
    }
    namen
};
const LIVE_ANZAHL: usize = live_namen().1;
/// Mehr passen neben [`EFFEKT_LOSLASSEN`] nicht in ein Byte.
const LIVE_HOECHSTENS: usize = 0x80;

const fn gleicher_name(a: &str, b: &str) -> bool {
    let (a, b) = (a.as_bytes(), b.as_bytes());
    if a.len() != b.len() {
        return false;
    }
    let mut i = 0;
    while i < a.len() {
        if a[i] != b[i] {
            return false;
        }
        i += 1;
    }
    true
}

/// Zur Übersetzungszeit: die älteren Namen, dann jeder neue aus den Tafeln, und ihre Anzahl.
const fn live_namen() -> ([&'static str; LIVE_HOECHSTENS], usize) {
    use crate::projekt::spurtafeln::TAFELN;
    let mut namen = [""; LIVE_HOECHSTENS];
    let mut n = 0;
    while n < LIVE_AELTERE.len() {
        namen[n] = LIVE_AELTERE[n];
        n += 1;
    }
    let mut t = 0;
    while t < TAFELN.len() {
        let mut r = 0;
        while r < TAFELN[t].regler.len() {
            let name = TAFELN[t].regler[r].name;
            let mut i = 0;
            while i < n && !gleicher_name(namen[i], name) {
                i += 1;
            }
            if i == n {
                namen[n] = name;
                n += 1;
            }
            r += 1;
        }
        t += 1;
    }
    (namen, n)
}

const LIVE_AELTERE: [&str; 33] = [
    "mix",
    "beats",
    "length",
    "damping",
    "cutoffHz",
    "resonanceQ",
    "driveDb",
    "thresholdDbfs",
    "ratio",
    "attackMs",
    "releaseMs",
    "kneeDb",
    "makeupDb",
    // Verzerrerkette, Kennungen 13 bis 20; sie rampt jeden Wert selbst nach dem Abstand der Werte.
    "splitHz",
    "bodyDb",
    "biteHz",
    "distortionDb",
    "hardness",
    "asymmetry",
    "toneHz",
    "tightness",
    // Bewegung, Kennungen 21 bis 25; Art und Stufen sind Bau.
    "rateHz",
    "rateBeats",
    "depth",
    "width",
    "color",
    // Takttor, Kennungen 26 bis 32, dazu `depth` (23). `step` ist ein Schritt als Kode
    // (`dsp::takttor::schritt_kode`): So lässt sich das Schrittbild im Lauf zeichnen, ohne die Folge umzubauen.
    "openMs",
    "closeMs",
    "gloss",
    "holdBeats",
    "stepBeats",
    "stepCount",
    "step",
];
pub(crate) const LIVE_MIX: u8 = 0;
pub(crate) const LIVE_BEATS: u8 = 1;
pub(crate) const LIVE_LAENGE: u8 = 2;
pub(crate) const LIVE_DAEMPFUNG: u8 = 3;
/// Die Periode der Bewegung in Schlägen (`rateBeats`): eine Wahl, sie gleitet nicht.
pub(crate) const LIVE_PERIODE: u8 = 22;
/// Ab hier stehen die Wahlen des Takttors (`holdBeats` bis `step`); sie gleiten nicht.
pub(crate) const LIVE_TORWAHL: u8 = 29;
/// Ein Schritt des Takttors als Kode.
pub(crate) const LIVE_TORSCHRITT: u8 = 32;

/// Zusatz an der Kennung eines Live-Werts: Die Hand lässt den Regler los, eine Fahrt übernimmt ihn wieder.
pub const EFFEKT_LOSLASSEN: u8 = 0x80;

/// Ob Fahrt und Hand einen Regler in Oktaven führen, wie man ihn auf dem Regler fühlt.
pub(crate) fn effekt_in_oktaven(name: &str) -> bool {
    use crate::projekt::spurtafeln::{Reglerart, regler_nach_name};
    ["cutoffHz", "splitHz", "biteHz", "toneHz", "rateHz"].contains(&name)
        || regler_nach_name(name).is_some_and(|r| r.art == Reglerart::Oktaven)
}

/// Die Kurzform einer Effektkennung für den Callback: Eine Spur trägt höchstens acht Effekte.
pub(crate) fn effekt_kurz(id: &str) -> u32 {
    id.bytes().fold(0x811c_9dc5, |h, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Die Bauart eines Effekts: Art und alles, was kein Live-Wert ist — Wahlen wie Filterart, Box oder Bandart, das
/// Schrittbild. Steuerpfad: einmal je Bau.
pub(crate) fn effekt_bau(e: &Effect) -> u64 {
    let mut h = 0xcbf2_9ce4_8422_2325u64;
    let mut nimm = |text: &str| {
        for b in text.bytes().chain([0]) {
            h = (h ^ u64::from(b)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    };
    nimm(&format!("{:?}", e.kind));
    for (name, wert) in crate::projekt::spureffekte::ergaenzt(e).iter() {
        nimm(name);
        let live = wert.is_number()
            && effekt_live_kennung(name).is_some_and(|k| effekt_live_passt(e.kind, k));
        if !live {
            nimm(&wert.to_string());
        }
    }
    h
}

/// Der gespeicherte Wert jedes Live-Reglers eines Effekts in der Reihenfolge der Tafel; `NaN`, wo er keinen hat.
pub(crate) fn effekt_basiswerte(e: &Effect) -> [f32; EFFEKT_LIVE_PARAMETER.len()] {
    let vorgabe = crate::projekt::effekt_parameter::default_effekt_parameter(e.kind);
    std::array::from_fn(|i| {
        let name = EFFEKT_LIVE_PARAMETER.get(i).copied().unwrap_or("");
        match i as u8 {
            LIVE_MIX => e.mix as f32,
            LIVE_BEATS => e.beats as f32,
            LIVE_LAENGE => e.length as f32,
            LIVE_DAEMPFUNG => e.damping as f32,
            _ => e
                .parameters
                .get(name)
                .or_else(|| vorgabe.get(name))
                .and_then(serde_json::Value::as_f64)
                .map_or(f32::NAN, |v| v as f32),
        }
    })
}

/// Die Kennung zu einem Parameternamen, `None` für alles, was kein Live-Wert ist.
pub fn effekt_live_kennung(name: &str) -> Option<u8> {
    EFFEKT_LIVE_PARAMETER
        .iter()
        .position(|n| *n == name)
        .map(|i| i as u8)
}

/// Ob der Parameter zur Art gehört: Echo kennt Mix, Beats, Länge (Rückkopplung) und Dämpfung, der Hall Mix, Länge
/// (Raumgrösse) und Dämpfung, die Vollsignal-Inserts Mix und ihre eigenen benannten Parameter.
pub fn effekt_live_passt(kind: crate::projekt::EffectKind, kennung: u8) -> bool {
    use crate::projekt::EffectKind as K;
    if kennung != LIVE_MIX
        && let Some(tafel) = crate::projekt::spureffekte::spurtafel(kind)
    {
        return EFFEKT_LIVE_PARAMETER
            .get(usize::from(kennung))
            .is_some_and(|name| tafel.regler(name).is_some());
    }
    match kennung {
        LIVE_MIX => true,
        LIVE_BEATS => kind == K::Echo,
        LIVE_LAENGE | LIVE_DAEMPFUNG => matches!(kind, K::Echo | K::Hall),
        4 | 5 => kind == K::Filter,
        6 => kind == K::Saturation,
        7..=12 => kind == K::Compressor,
        13..=20 => kind == K::DistortionChain,
        23 => matches!(kind, K::Movement | K::Gate),
        21..=25 => kind == K::Movement,
        26..=LIVE_TORSCHRITT => kind == K::Gate,
        _ => false,
    }
}

/// Wie ein Live-Wert eines Spureffekts unter der Hand läuft: `(springt, in Oktaven)`. Für Regler, die nur ältere Arten
/// haben, `(false, false)`.
pub(crate) fn effekt_live_gang(kennung: u8) -> (bool, bool) {
    use crate::projekt::spurtafeln::{Reglerart, regler_nach_name};
    EFFEKT_LIVE_PARAMETER
        .get(usize::from(kennung))
        .and_then(|name| regler_nach_name(name))
        .map_or((false, false), |r| {
            let oktaven = r.art == Reglerart::Oktaven && kennung > LIVE_TORSCHRITT;
            (r.art.springt(), oktaven)
        })
}

/// Der Wert eines Live-Parameters in einem Effekt; `None`, wenn er fehlt oder keine Zahl ist.
pub fn effekt_live_wert(e: &Effect, kennung: u8) -> Option<f64> {
    match kennung {
        LIVE_MIX => Some(e.mix),
        LIVE_BEATS => Some(e.beats),
        LIVE_LAENGE => Some(e.length),
        LIVE_DAEMPFUNG => Some(e.damping),
        k => {
            let name = *EFFEKT_LIVE_PARAMETER.get(usize::from(k))?;
            match e.parameters.get(name) {
                Some(wert) => wert.as_f64(),
                None => crate::projekt::spureffekte::vorgabe_wenn_er_fehlt(e.kind, name),
            }
        }
    }
}

/// Setzt einen Live-Parameter im Effekt (Steuerpfad: eine Kopie, die danach geprüft wird). Ein benannter Parameter
/// wird nur ersetzt, nicht angelegt — fehlt er, ist es kein Live-Wert dieses Effekts. Angelegt wird allein ein Regler,
/// der nach seiner Art dazukam.
pub fn setze_effekt_live_wert(e: &mut Effect, kennung: u8, wert: f64) -> Result<(), String> {
    if !effekt_live_passt(e.kind, kennung) {
        return Err(format!(
            "{} gehört nicht zu diesem Effekt",
            EFFEKT_LIVE_PARAMETER
                .get(usize::from(kennung))
                .unwrap_or(&"?")
        ));
    }
    match kennung {
        LIVE_MIX => e.mix = wert,
        LIVE_BEATS => e.beats = wert,
        LIVE_LAENGE => e.length = wert,
        LIVE_DAEMPFUNG => e.damping = wert,
        LIVE_TORSCHRITT => {
            let (index, level, length, tie) =
                super::dsp::tor_schritt_aus_kode(wert).ok_or("step ist kein Schrittkode")?;
            let schritt = e
                .parameters
                .get_mut("steps")
                .and_then(serde_json::Value::as_array_mut)
                .and_then(|s| s.get_mut(index))
                .ok_or("Diesen Schritt hat das Takttor nicht")?;
            *schritt = serde_json::json!({"level": level, "length": length.max(0.05), "tie": tie});
        }
        // Die Schrittzahl ist im Projekt eine ganze Zahl.
        k if EFFEKT_LIVE_PARAMETER.get(usize::from(k)) == Some(&"stepCount") => {
            if wert.fract() != 0.0 || !(1.0..=32.0).contains(&wert) {
                return Err("stepCount ist 1 bis 32".into());
            }
            e.parameters
                .insert("stepCount".into(), serde_json::json!(wert as u8));
        }
        k => {
            let name = EFFEKT_LIVE_PARAMETER[usize::from(k)];
            if !e.parameters.contains_key(name)
                && crate::projekt::spureffekte::vorgabe_wenn_er_fehlt(e.kind, name).is_none()
            {
                return Err(format!("{name} fehlt in diesem Effekt"));
            }
            e.parameters.insert(name.into(), serde_json::json!(wert));
        }
    }
    Ok(())
}

/// Welche Effekte der Bau einsetzt — dieselbe Regel wie [`Effektfolge::vorbereiten`] (Kanal mit Vorgabewerten,
/// Send 1, keine Mixbahn): eingeschaltet, nicht umgangen, Mix über null. Ein Live-Wert zählt seinen Platz nur unter
/// diesen; der Steuerpfad merkt sich das Bild beim Bau (`Stand::klingt`), damit ein Wert nie den falschen Effekt trifft.
pub fn klingende_effekte(effekte: &[Effect]) -> Vec<bool> {
    let kanal = ChannelSettings::default();
    effekte
        .iter()
        .map(|e| super::arrangementkanal::effekt_aktiv(&kanal, e, || false))
        .collect()
}

/// Ein Wert für den Callback: Platz unter den gebauten Effekten, Kennung, Wert.
pub type LiveWert = (u8, u8, f32);

/// Unterscheidet sich `neu` von `alt` nur in Werten? Gleich sein müssen Länge, Kennungen, Arten, Reihenfolge,
/// Ein/Aus und Umgehen, das Bild der gebauten Effekte (`klingt`, vom Bau gemerkt — ein Mix, der auf null fällt oder
/// von null kommt, ist Struktur) und je benanntem Parameter sein Schlüssel; ein geänderter Wert muss ein
/// Live-Parameter seiner Art und eine Zahl sein (die Filterart etwa ist keiner). Dann die Werte, die der Callback
/// braucht — nur für gebaute Effekte, die übrigen klingen ohnehin nicht.
pub fn nur_werte(alt: &[Effect], klingt: &[bool], neu: &[Effect]) -> Option<Vec<LiveWert>> {
    if alt.len() != neu.len() || klingt.len() != neu.len() || klingende_effekte(neu) != klingt {
        return None;
    }
    let mut werte = Vec::new();
    let mut gebaut = 0u8;
    for ((a, n), &k) in alt.iter().zip(neu).zip(klingt) {
        let ergaenzt = crate::projekt::spureffekte::ergaenzt;
        let (alte, neue) = (ergaenzt(a), ergaenzt(n));
        if a.id != n.id
            || a.kind != n.kind
            || a.enabled != n.enabled
            || a.bypassed != n.bypassed
            || !alte.keys().eq(neue.keys())
        {
            return None;
        }
        for (name, wa) in alte.iter() {
            let wn = neue.get(name)?;
            if name == "steps" && n.kind == crate::projekt::EffectKind::Gate {
                let (alt, neu) = (wa.as_array()?, wn.as_array()?);
                if alt.len() != neu.len() {
                    return None;
                }
                for (i, (_, s)) in alt.iter().zip(neu).enumerate().filter(|(_, (x, y))| x != y) {
                    let kode = super::dsp::tor_schritt_kode(
                        i,
                        s["level"].as_f64()?,
                        s["length"].as_f64()?,
                        s["tie"].as_bool()?,
                    );
                    if k {
                        werte.push((gebaut, LIVE_TORSCHRITT, kode));
                    }
                }
                continue;
            }
            if wa != wn
                && !(effekt_live_kennung(name)
                    .is_some_and(|kennung| effekt_live_passt(n.kind, kennung))
                    && wa.is_number()
                    && wn.is_number())
            {
                return None;
            }
        }
        for kennung in 0..EFFEKT_LIVE_PARAMETER.len() as u8 {
            let (va, vn) = (effekt_live_wert(a, kennung), effekt_live_wert(n, kennung));
            if va == vn {
                continue;
            }
            // Ein Feld, das die Art nicht stellt (Beats eines Halls, Länge eines Filters), ändert keinen Ton — aber
            // es ist auch keine Sache des Live-Wegs: Die Prüfung der Folge entscheidet, ob es zulässig ist.
            if !effekt_live_passt(n.kind, kennung) {
                return None;
            }
            if k && let Some(v) = vn {
                werte.push((gebaut, kennung, v as f32));
            }
        }
        if k {
            gebaut = gebaut.checked_add(1)?;
        }
    }
    Some(werte)
}

/// Die Kette eines Kanals im Callback. Vier Zeiger, keine Reservierung je Deck oder Stimme ohne Effekte.
#[derive(Debug, Default)]
pub(crate) struct KanalFolge {
    aktuell: Option<Box<Effektfolge>>,
    wartend: Option<Box<Effektfolge>>,
    /// Die abgelöste Kette bis zur Abholung über [`KanalFolge::abfall`].
    abgeloest: Option<Box<Effektfolge>>,
    /// Eine alte Kette, die als Ganzes neben der neuen ausklingt (`arrangementkanal::laege_offen`); ist sie fertig, kommt
    /// auch sie über [`KanalFolge::abfall`] heraus.
    ausklang: Option<Box<Effektfolge>>,
    bewegt: bool,
    /// Eine Live-Ansicht sieht der Spur zu: Hinter jedem Effekt wird die Spitze gemerkt.
    horcht: bool,
}

impl KanalFolge {
    /// Setzt die neue Kette ein und quittiert sie. Läuft noch ein Übergang, wartet sie auf sein Ende.
    pub(crate) fn setze(&mut self, neu: Box<Effektfolge>) -> Option<Box<Effektfolge>> {
        if self.wartend.is_none() && self.darf_tauschen() && self.platz_daneben(&neu) {
            self.tausche(neu, false);
            return None;
        }
        self.bewegt = true;
        self.wartend.replace(neu)
    }

    /// Nur bei sicher stillem Eingang aufrufen: Ist auch die alte Kette ausgeklungen, gilt die neue ohne Übergang.
    /// Eine alte Fahne klingt wie sonst aus.
    pub(crate) fn replace_silent(&mut self, neu: Box<Effektfolge>) -> Option<Box<Effektfolge>> {
        if self.darf_tauschen() && self.ruht() {
            self.tausche(neu, true);
            return None;
        }
        self.setze(neu)
    }

    /// Kein Übergang im Gang, und der Platz für die abgelöste Kette ist frei.
    fn darf_tauschen(&self) -> bool {
        self.abgeloest.is_none()
            && self
                .aktuell
                .as_ref()
                .is_none_or(|f| !f.wandel.im_uebergang())
            && self.ausklang.as_ref().is_none_or(|f| !f.wandel.haelt_auf())
    }

    /// Muss die alte Kette als Ganzes ausklingen und tut das schon eine ältere, endet diese in 50 ms. Gefragt wird
    /// einmal, danach hält [`KanalFolge::darf_tauschen`] ihn auf.
    fn platz_daneben(&mut self, neu: &Effektfolge) -> bool {
        let Some(aelter) = self.ausklang.as_deref_mut() else {
            return true;
        };
        let offen = self
            .aktuell
            .as_ref()
            .is_some_and(|f| laege_offen(&f.kanal, &neu.kanal));
        if offen {
            aelter.wandel.eile();
        }
        !offen
    }

    fn tausche(&mut self, mut neu: Box<Effektfolge>, still: bool) {
        let Effektfolge { kanal, wandel, .. } = neu.as_mut();
        let mut daneben = false;
        match self.aktuell.as_deref_mut() {
            Some(alt) if !still && self.ausklang.is_none() && laege_offen(&alt.kanal, kanal) => {
                daneben = true;
                alt.wandel.geht_ganz();
                wandel.beginne(kanal, true);
            }
            Some(alt) if !still => wandel.uebernimm(kanal, &mut alt.kanal, &mut alt.wandel),
            // Die erste Kette, oder alles schweigt: Dann gilt sie, wie sie gebaut ist.
            _ => wandel.beginne(kanal, still),
        }
        neu.angewendet.stream.store(neu.stream, Ordering::Relaxed);
        neu.angewendet
            .revision
            .store(neu.revision, Ordering::Release);
        let alt = self.aktuell.replace(neu);
        if daneben {
            self.ausklang = alt;
        } else {
            self.abgeloest = alt;
        }
        self.bewegt = self.geht_etwas();
    }

    /// Ob etwas kommt, geht, ausklingt oder wartet.
    fn geht_etwas(&self) -> bool {
        self.wartend.is_some()
            || self.aktuell.as_ref().is_some_and(|f| f.wandel.laeuft())
            || self
                .ausklang
                .as_ref()
                .is_some_and(|f| f.wandel.klingt_daneben())
    }

    /// Die abgelöste Kette. In ihr rechnet nichts mehr: Was noch klingt, ist in die neue umgezogen, und eine Kette, die
    /// als Ganzes ausklang, ist fertig.
    pub(crate) fn abfall(&mut self) -> Option<Box<Effektfolge>> {
        self.abgeloest
            .take()
            .or_else(|| self.ausklang.take_if(|f| !f.wandel.klingt_daneben()))
    }

    /// Drei Vergleiche, kein Zugriff.
    #[inline]
    pub(crate) fn wartet(&self) -> bool {
        self.wartend.is_some() || self.abgeloest.is_some() || self.ausklang.is_some()
    }

    /// Ob die Folge einen ganzen Block Wort für Wort durchlässt: keine Folge eingesetzt. Dann gibt
    /// [`KanalFolge::schritt`] den Eingang zurück, ohne einen Zustand zu berühren — die Antwort bleibt für jeden
    /// weiteren Frame dieselbe, und der Blockweg des Mischers ruft die Folge nicht.
    #[inline]
    pub(crate) fn durchlass(&self) -> bool {
        self.aktuell.is_none()
    }

    #[inline]
    pub(crate) fn schritt(&mut self, l: f32, r: f32) -> (f32, f32) {
        if self.bewegt | self.horcht {
            return self.schritt_im_wandel(l, r);
        }
        match self.aktuell.as_mut() {
            Some(folge) => folge.kanal.schritt_vor_fader(l, r),
            None => (l, r),
        }
    }

    /// Der Frame, solange etwas kommt, geht, ausklingt oder wartet, oder solange jemand zusieht. Zusehen ändert am Ton kein
    /// Bit: Es sind dieselben Schritte, hinter jedem wird nur sein Betrag verglichen.
    #[inline(never)]
    fn schritt_im_wandel(&mut self, l: f32, r: f32) -> (f32, f32) {
        let Some(folge) = self.aktuell.as_mut() else {
            self.bewegt = false;
            return (l, r);
        };
        // Eine ganze alte Kette klingt daneben aus: Sie hört den Eingang gehen, die neue hört ihn kommen.
        let (daneben, (l, r)) = match self.ausklang.as_deref_mut() {
            Some(alt) if alt.wandel.klingt_daneben() => {
                let (nass, a) = alt.wandel.schritt_daneben(&mut alt.kanal, l, r);
                (Some(nass), (l * a, r * a))
            }
            _ => (None, (l, r)),
        };
        let Effektfolge {
            kanal,
            wandel,
            spitzen,
            ..
        } = folge.as_mut();
        let neu = if self.horcht {
            let mut merke = |platz: usize, (l, r): (f32, f32)| {
                if let Some(spitze) = spitzen.get_mut(platz) {
                    *spitze = spitze.max(l.abs()).max(r.abs());
                }
            };
            merke(0, (l, r));
            wandel.schritt(kanal, l, r, merke)
        } else {
            wandel.schritt(kanal, l, r, |_, _| {})
        };
        let aus = match daneben {
            Some(nass) => (neu.0 + nass.0, neu.1 + nass.1),
            None => neu,
        };
        if self.wartend.is_some()
            && self.darf_tauschen()
            && let Some(neu) = self.wartend.take()
        {
            if self.platz_daneben(&neu) {
                self.tausche(neu, false);
            } else {
                self.wartend = Some(neu);
            }
        }
        self.bewegt = self.geht_etwas();
        aus
    }

    /// Ein Live-Wert für die gebaute Folge: Er gilt nur, wenn `revision` die Baurevision der klingenden Folge ist.
    /// Eine ältere oder fremde Revision ändert nichts: Dann zählt `index` in einer anderen Folge. `gleiten`: ein Wert
    /// der Hand, der über den Abstand der Werte gleitet.
    #[inline]
    pub(crate) fn live_wert(
        &mut self,
        revision: u64,
        index: u8,
        kennung: u8,
        wert: f32,
        gleiten: bool,
    ) {
        let ziel = if self
            .aktuell
            .as_ref()
            .is_some_and(|f| f.revision == revision)
        {
            self.aktuell.as_mut()
        } else {
            self.wartend.as_mut().filter(|f| f.revision == revision)
        };
        if let Some(folge) = ziel {
            folge
                .kanal
                .effekt_live(usize::from(index), kennung, wert, gleiten);
        }
    }

    /// Ein neues Tempo. Was schon ausklingt, behält seine Zeit.
    pub(crate) fn tempo(&mut self, bpm: f64) {
        for f in [&mut self.aktuell, &mut self.wartend].into_iter().flatten() {
            f.kanal.tempo(bpm);
        }
    }

    /// Ein neuer Lauf des Sequenzers beginnt.
    pub(crate) fn lauf_beginnt(&mut self) {
        for f in [&mut self.aktuell, &mut self.wartend].into_iter().flatten() {
            f.kanal.lauf_beginnt();
        }
    }

    /// Der Sequenzer oder das Deck dieses Kanals hält an.
    pub(crate) fn lauf_endet(&mut self) {
        for f in self.alle() {
            f.kanal.lauf_endet();
        }
    }

    /// Jede Kette, die noch etwas hört: die klingende, eine wartende und die, die daneben ausklingt.
    #[inline]
    fn alle(&mut self) -> impl Iterator<Item = &mut Box<Effektfolge>> {
        [&mut self.aktuell, &mut self.wartend, &mut self.ausklang]
            .into_iter()
            .flatten()
    }

    /// Ein Anschlag der Stimme `stimme` für Takttore, die auf sie hören; ohne Folge ein Vergleich.
    #[inline]
    pub(crate) fn anschlag(&mut self, stimme: usize, staerke: u8) {
        for f in self.alle() {
            f.kanal.anschlag(stimme, staerke);
        }
    }

    /// Die Spur dieser Folge schlägt an, `schlaege` weit im Stück (`KanonischerKanal::lage_am_anschlag`).
    #[inline]
    pub(crate) fn lage_am_anschlag(&mut self, schlaege: f64) {
        for f in self.alle() {
            f.kanal.lage_am_anschlag(schlaege);
        }
    }

    #[inline]
    pub(crate) fn fahrt_wert(&mut self, effekt: u32, kennung: u8, wert: f32) {
        for f in self.alle() {
            f.kanal.fahrt_wert(effekt, kennung, wert);
        }
    }

    /// Die Fahrt gibt den Regler frei: Sein gespeicherter Wert gilt wieder.
    pub(crate) fn fahrt_frei(&mut self, effekt: u32, kennung: u8) {
        for f in self.alle() {
            f.kanal.fahrt_frei(effekt, kennung);
        }
    }

    /// Die Lage im Takt für Bewegungen, deren Rate im Takt läuft; ohne Folge ein Vergleich.
    #[inline]
    pub(crate) fn schlaglage(&mut self, schlaege: f64) {
        for f in self.alle() {
            f.kanal.schlaglage(schlaege);
        }
    }

    /// Ob eine Live-Ansicht der Spur zusieht; nur, wenn es sich ändert.
    #[inline]
    pub(crate) fn horche(&mut self, an: bool) {
        self.horcht = an;
    }

    pub(crate) fn lies_kette(&mut self) -> Kette {
        self.aktuell.as_mut().map_or(Kette::KEINE, |f| {
            f.kanal.beschreibe(std::mem::take(&mut f.spitzen))
        })
    }

    pub(crate) fn ruht(&self) -> bool {
        !self.bewegt && self.aktuell.as_ref().is_none_or(|f| f.kanal.ruht())
    }

    pub(crate) fn saeubere(&mut self) {
        for f in [&mut self.aktuell, &mut self.ausklang]
            .into_iter()
            .flatten()
        {
            f.kanal.saeubere();
            f.wandel.saeubere();
        }
    }

    /// Nur Tests: wie viele Kerne gerade ausklingen; eine ganze Kette zählt als einer.
    #[cfg(test)]
    pub(crate) fn test_klingen_aus(&self) -> usize {
        let daneben = self.ausklang.as_ref();
        self.aktuell
            .as_ref()
            .map_or(0, |f| f.wandel.test_klingen_aus())
            + usize::from(daneben.is_some_and(|f| f.wandel.klingt_daneben()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{EffectKind, ObjectId, Parameters};

    fn echo(id: &str) -> Effect {
        Effect {
            id: ObjectId(id.into()),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.7,
            beats: 0.125,
            length: 0.4,
            damping: 0.2,
            parameters: Parameters::new(),
        }
    }

    #[test]
    fn leer_ist_bitgleich_auch_bei_negativer_null() {
        let mut kanal = KanalFolge::default();
        for x in [0.0f32, -0.0, 0.25, -1.0] {
            assert_eq!(kanal.schritt(x, -x).0.to_bits(), x.to_bits());
        }
        assert!(kanal.ruht());
        let _ =
            kanal.setze(Effektfolge::vorbereiten(&[], 48_000, 120.0, 1, Arc::default()).unwrap());
        for _ in 0..2000 {
            assert_eq!(kanal.schritt(-0.0, 0.0).0.to_bits(), (-0.0f32).to_bits());
        }
    }

    /// Zusehen ändert kein Bit, und hinter jedem Platz steht sein eigener Pegel, auch während eines Umbaus und danach.
    /// Verglichen wird mit den kürzeren Ketten: Hinter dem ersten Effekt klingt, was die Kette aus ihm allein gibt.
    #[test]
    fn wer_zusieht_hoert_jeden_platz_und_aendert_nichts() {
        let effekt = |id: &str, kind, parameter: &[(&str, f64)]| Effect {
            kind,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: parameter
                .iter()
                .map(|(name, wert)| ((*name).to_owned(), serde_json::json!(wert)))
                .collect(),
            ..echo(id)
        };
        let druck = effekt(
            "druck",
            EffectKind::Compressor,
            &[
                ("thresholdDbfs", -30.0),
                ("ratio", 4.0),
                ("attackMs", 1.0),
                ("releaseMs", 100.0),
                ("kneeDb", 0.0),
                ("makeupDb", 0.0),
            ],
        );
        let hall = echo("hall");
        let bau = |effekte: &[Effect], revision| {
            Effektfolge::vorbereiten(effekte, 48_000, 120.0, revision, Arc::default()).unwrap()
        };
        // Ein Lauf: 0,2 s Kompressor allein, dann kommt ein Echo dahinter. Je Block die Kette, wie sie eine Ansicht liest.
        let lauf = |horcht: bool| {
            let mut kanal = KanalFolge::default();
            kanal.horche(horcht);
            let _ = kanal.setze(bau(std::slice::from_ref(&druck), 1));
            let (mut ton, mut ketten) = (Vec::new(), Vec::new());
            for block in 0..60 {
                if block == 20 {
                    let _ = kanal.setze(bau(&[druck.clone(), hall.clone()], 2));
                }
                for i in 0..480 {
                    let x = ((block * 480 + i) as f32 * 0.05).sin() * 0.5;
                    let (l, r) = kanal.schritt(x, -0.5 * x);
                    ton.push([l.to_bits(), r.to_bits()]);
                }
                ketten.push(kanal.lies_kette());
                drop(kanal.abfall());
            }
            (ton, ketten)
        };
        let (still, blind) = lauf(false);
        let (offen, ketten) = lauf(true);
        assert!(still == offen, "die Ausgabe bleibt Bit für Bit");
        assert!(
            blind.iter().all(|k| k.ein == 0.0),
            "ohne Zuschauer wird nichts gemerkt"
        );
        let laut = |ab: usize| {
            let frames = offen.iter().skip(ab * 480).take(480);
            frames.fold(0.0f32, |s, w| {
                w.iter().fold(s, |s, b| s.max(f32::from_bits(*b).abs()))
            })
        };
        // Der Kompressor allein: hinein 0,5, heraus genau die Spitze der Ausgabe.
        let k = ketten[10];
        assert!((k.ein - 0.5).abs() < 1e-3, "{}", k.ein);
        assert_eq!(
            (k.plaetze[0].kurz, k.plaetze[0].pegel),
            (effekt_kurz("druck"), laut(10))
        );
        assert_eq!(k.plaetze[1].kurz, 0);
        // −6 dBFS über −30 dBFS mit 4:1: 24 dB zu viel, 18 davon nimmt er weg; heraus kommen sie auch.
        let gemindert = -20.0 * (k.plaetze[0].pegel / k.ein).log10();
        assert!((gemindert - 18.0).abs() < 1.5, "{gemindert}");
        // Sein Fühler steht auf der Kennlinie: drei Viertel dessen, was über der Schwelle liegt, ist die Minderung.
        assert!(
            ((k.plaetze[0].jetzt + 30.0) * 0.75 - gemindert).abs() < 1.5,
            "{:?}",
            k.plaetze[0]
        );
        for ab in [20, 21, 40, 59] {
            let k = ketten[ab];
            assert_eq!(k.plaetze[1].kurz, effekt_kurz("hall"), "Block {ab}");
            assert_eq!(k.plaetze[1].pegel, laut(ab), "Block {ab}");
            assert!(k.plaetze[1].jetzt.is_nan(), "ein Echo nennt nichts");
            assert!(
                (k.plaetze[0].pegel - ketten[10].plaetze[0].pegel).abs() < 2e-3,
                "Block {ab}: {:?}",
                k.plaetze[0]
            );
        }
        // Danach beginnt die Spitze neu, und ohne Kette gibt es keine.
        let mut kette = ketten[59];
        kette.beginne();
        assert_eq!((kette.ein, kette.plaetze[1].pegel), (0.0, 0.0));
        kette.nimm(&ketten[10]);
        assert_eq!(
            (kette.ein, kette.plaetze[0]),
            (ketten[10].ein, ketten[10].plaetze[0])
        );
        kette.nimm(&Kette::KEINE);
        assert!(kette.ein.is_nan());
        assert!(KanalFolge::default().lies_kette().ein.is_nan());
    }

    #[test]
    fn einheiten_ids_und_budget_werden_vor_dem_bau_geprueft() {
        assert!(pruefe(&[echo("a"), echo("b")]).is_ok());
        assert!(pruefe(&[echo("a"), echo("a")]).is_err());
        assert!(pruefe(&vec![echo("a"); 9]).is_err());
        let mut e = echo("a");
        e.length = 2.0;
        assert!(pruefe(&[e]).is_err());
        let mut e = echo("a");
        e.mix = f64::NAN;
        assert!(pruefe(&[e]).is_err());
    }

    #[test]
    fn wechsel_quittiert_sofort_und_gibt_besitz_zurueck() {
        let quittung = Arc::new(EffektQuittung::default());
        let bau = |effekte: &[Effect], revision| {
            Effektfolge::vorbereiten(effekte, 48_000, 120.0, revision, quittung.clone()).unwrap()
        };
        let mut kanal = KanalFolge::default();
        assert!(kanal.setze(bau(&[echo("a")], 1)).is_none());
        assert_eq!(quittung.revision.load(Ordering::Acquire), 1);
        assert!(kanal.abfall().is_none(), "die erste Kette löst keine ab");
        for _ in 0..2000 {
            kanal.schritt(0.2, -0.2);
        }
        assert!(kanal.setze(bau(&[], 2)).is_none());
        assert_eq!(quittung.revision.load(Ordering::Acquire), 2);
        assert!(kanal.wartet(), "der alte Kasten liegt zur Abholung bereit");
        assert!(kanal.abfall().is_some());
        assert!(kanal.abfall().is_none());
        assert_eq!(kanal.test_klingen_aus(), 1, "das Echo klingt aus");
    }

    /// Der letzte gilt, sobald der Übergang vorbei und der alte Kasten abgeholt ist.
    #[test]
    fn ueberholter_umbau_wird_ohne_freigabe_im_callback_zurueckgegeben() {
        let bau = |effekte: &[Effect], revision, quittung: &Arc<EffektQuittung>| {
            Effektfolge::vorbereiten(effekte, 48_000, 120.0, revision, quittung.clone()).unwrap()
        };
        let mut k = KanalFolge::default();
        let (veraltet, letzte) = (Arc::default(), Arc::default());
        assert!(k.setze(bau(&[], 1, &Arc::default())).is_none());
        assert!(k.setze(bau(&[echo("alt")], 2, &Arc::default())).is_none());
        assert!(k.setze(bau(&[], 3, &veraltet)).is_none(), "er wartet");
        let zurueck = k.setze(bau(&[echo("neu")], 4, &letzte));
        // Der Test ist Steuerpfad: Erst hier darf der verdrängte Kasten fallen.
        assert_eq!(zurueck.map(|f| f.revision), Some(3));
        assert_eq!(veraltet.revision.load(Ordering::Acquire), 0);
        for _ in 0..2_000 {
            k.schritt(0.0, 0.0);
        }
        assert_eq!(
            letzte.revision.load(Ordering::Acquire),
            0,
            "der alte Kasten liegt noch da"
        );
        assert!(k.abfall().is_some());
        k.schritt(0.0, 0.0);
        assert_eq!(letzte.revision.load(Ordering::Acquire), 4);
    }

    #[test]
    fn zwei_serielle_echos_haben_auch_den_zweiten_kreuzterm() {
        for rate in [44_100, 48_000, 96_000] {
            let mut a = echo("a");
            a.mix = 1.0;
            a.beats = 0.02;
            a.length = 0.0;
            a.damping = 0.0;
            let mut b = a.clone();
            b.id = ObjectId("b".into());
            let mut f = Effektfolge::vorbereiten(&[a, b], rate, 120.0, 1, Arc::default()).unwrap();
            for _ in 0..2048 {
                f.kanal.schritt_vor_fader(0.0, 0.0);
            }
            let delay = rate as usize / 100;
            let mut erste = 0.0f32;
            let mut zweite = 0.0f32;
            for frame in 0..=delay * 2 {
                let input = if frame == 0 { 1.0 } else { 0.0 };
                let (l, r) = f.kanal.schritt_vor_fader(input, 0.0);
                assert_eq!(r, 0.0, "Rechter Kanal darf kein Signal erfinden");
                if frame == delay {
                    erste = l;
                }
                if frame == delay * 2 {
                    zweite = l;
                }
            }
            assert!(
                (erste - 2.0).abs() < 1e-4,
                "Zwei parallele Beiträge allein wären unzureichend: {erste}"
            );
            assert!(
                (zweite - 1.0).abs() < 1e-4,
                "Die serielle Folge braucht den Kreuzterm: {zweite}"
            );
        }
    }

    #[test]
    fn bypass_und_nullmix_veraendern_keine_samples() {
        let eingang = |n: usize| match n {
            0 => 0.9f32,
            1 => -0.0,
            2 => 0.3,
            3 => -0.7,
            _ => 0.0,
        };
        for bypass in [true, false] {
            let mut e = echo("neutral");
            e.bypassed = bypass;
            e.mix = if bypass { 0.7 } else { 0.0 };
            let mut f = Effektfolge::vorbereiten(&[e], 48_000, 120.0, 1, Arc::default()).unwrap();
            for n in 0..7_000 {
                let input = eingang(n);
                let out = f.kanal.schritt_vor_fader(input, -input);
                assert_eq!(
                    (out.0.to_bits(), out.1.to_bits()),
                    (input.to_bits(), (-input).to_bits()),
                    "Bypass {bypass}, Frame {n}"
                );
            }
        }
        let mut f =
            Effektfolge::vorbereiten(&[echo("klingt")], 48_000, 120.0, 1, Arc::default()).unwrap();
        let fahne = (0..7_000)
            .map(|n| f.kanal.schritt_vor_fader(eingang(n), 0.0).0)
            .skip(100)
            .fold(0.0f32, |m, y| m.max(y.abs()));
        assert!(
            fahne > 0.05,
            "Kontrolle: das gemischte Echo hat keine Fahne ({fahne})"
        );
    }

    /// Der serielle Stimmenweg ist vom parallelen Send getrennt.
    #[test]
    fn serieller_stimmenweg_ist_vom_alten_send_getrennt() {
        let mut channel = ChannelSettings {
            effect_send: 0.0,
            effects: vec![echo("a")],
            ..ChannelSettings::default()
        };
        // Ein Impuls und danach über das Doppelte der Echoverzögerung (eine Achtel bei 120 BPM: 3000 Frames).
        let fahne = |kanal: &mut KanonischerKanal| {
            let mut groesste = 0.0f32;
            for i in 0..7_000 {
                let y = kanal
                    .schritt_vor_fader(if i == 0 { 1.0 } else { 0.0 }, 0.0)
                    .0;
                if i > 0 {
                    groesste = groesste.max(y.abs());
                }
            }
            groesste
        };
        let mut alt = KanonischerKanal::neu(&channel, 48_000, 120.0).unwrap();
        assert_eq!(
            alt.schritt_vor_fader(-0.0, 0.0).0.to_bits(),
            (-0.0f32).to_bits()
        );
        let trocken = fahne(&mut alt);
        assert_eq!(
            trocken, 0.0,
            "ohne Schalter und mit geschlossenem Send klingt nichts nach"
        );
        channel
            .legacy_parameters
            .insert("lv2SerialEffects".into(), serde_json::json!(true));
        let mut neu = KanonischerKanal::neu(&channel, 48_000, 120.0).unwrap();
        let nass = fahne(&mut neu);
        assert!(
            nass > 0.01,
            "Neuer Insert muss auch bei geschlossenem parallelem Send klingen ({nass})"
        );
    }

    #[test]
    fn vorgaben_der_oberflaeche_sind_gueltige_folgen() {
        let vorgaben: Vec<Effect> = serde_json::from_str(include_str!(
            "../../../proben/vertraege/effektvorgaben.json"
        ))
        .expect("die Vertragsdatei ist eine Effektliste");
        assert_eq!(
            vorgaben.len(),
            8 + crate::projekt::spurtafeln::TAFELN.len(),
            "acht ältere Arten und jede Tafel"
        );
        for e in &vorgaben {
            let einzeln = std::slice::from_ref(e);
            pruefe(einzeln).unwrap_or_else(|g| panic!("{}: {g}", e.id.0));
            crate::projekt::effekt_parameter::pruefe_effekt_parameter(e)
                .unwrap_or_else(|g| panic!("{}: {g}", e.id.0));
            pruefe_echozeit(einzeln, 120.0).unwrap_or_else(|g| panic!("{}: {g}", e.id.0));
            assert!(
                Effektfolge::vorbereiten(einzeln, 48_000, 120.0, 1, Arc::default()).is_ok(),
                "{}: der Bau scheitert",
                e.id.0
            );
        }
        let mut kaputt = vorgaben
            .iter()
            .find(|e| e.kind == EffectKind::Compressor)
            .expect("ein Kompressor steht im Vertrag")
            .clone();
        kaputt
            .parameters
            .insert("ratio".into(), serde_json::json!(0.5));
        assert!(
            pruefe(&[kaputt]).is_err(),
            "Kontrolle: Ratio 0,5 geht durch"
        );
    }

    fn hochpass(id: &str, cutoff: f64) -> Effect {
        Effect {
            id: ObjectId(id.into()),
            kind: EffectKind::Filter,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [
                ("mode".into(), serde_json::json!("highpass")),
                ("cutoffHz".into(), serde_json::json!(cutoff)),
                (
                    "resonanceQ".into(),
                    serde_json::json!(std::f64::consts::FRAC_1_SQRT_2),
                ),
            ]
            .into_iter()
            .collect(),
        }
    }

    /// Werte gegen Struktur. Ein umgangenes Echo, ein Filter, ein Echo: Cutoff und Dämpfung sind Werte und treffen
    /// die Plätze 0 und 1 unter den gebauten Effekten; die Dämpfung des umgangenen zählt nicht. Struktur ist jede
    /// Änderung an Filterart, Ein/Aus, Umgehen, Reihenfolge, Kennung, ein Mix, der auf null fällt, und ein Feld,
    /// das die Art nicht stellt.
    #[test]
    fn nur_werte_trennt_werte_von_struktur() {
        let mut umgangen = echo("u");
        umgangen.bypassed = true;
        let alt = vec![umgangen, hochpass("f", 1_000.0), echo("e")];
        let klingt = klingende_effekte(&alt);
        assert_eq!(klingt, [false, true, true]);
        let mut neu = alt.clone();
        neu[0].damping = 0.9;
        neu[1]
            .parameters
            .insert("cutoffHz".into(), serde_json::json!(2_500.0));
        neu[2].damping = 0.6;
        assert_eq!(
            nur_werte(&alt, &klingt, &neu),
            Some(vec![(0, 4, 2_500.0), (1, LIVE_DAEMPFUNG, 0.6)])
        );
        assert_eq!(nur_werte(&alt, &klingt, &alt), Some(Vec::new()));
        let struktur: [fn(&mut Vec<Effect>); 8] = [
            |f| {
                f[1].parameters
                    .insert("mode".into(), serde_json::json!("lowpass"));
            },
            |f| f[2].enabled = false,
            |f| f[2].mix = 0.0,
            |f| f[0].bypassed = false,
            |f| f.swap(1, 2),
            |f| f[2].id = ObjectId("x".into()),
            |f| f[1].beats = 2.0,
            |f| {
                f.pop();
            },
        ];
        for (nummer, aendere) in struktur.iter().enumerate() {
            let mut n = alt.clone();
            aendere(&mut n);
            assert!(nur_werte(&alt, &klingt, &n).is_none(), "Fall {nummer}");
        }
        assert_eq!(effekt_live_kennung("cutoffHz"), Some(4));
        assert!(effekt_live_kennung("mode").is_none());
        let mut e = echo("e");
        assert!(
            setze_effekt_live_wert(&mut e, 4, 900.0).is_err(),
            "kein Cutoff am Echo"
        );
        setze_effekt_live_wert(&mut e, LIVE_BEATS, 0.25).unwrap();
        assert_eq!(e.beats, 0.25);
    }

    /// Ein Live-Wert trifft nur die gebaute Revision. Ein Hochpass nimmt einer Gleichspannung alles; ein Wert mit
    /// fremder Revision ändert daran nichts. Mit der Baurevision gleitet der Mix auf null — in Schritten unter 0,01 —
    /// und steht danach Bit für Bit trocken, ohne Haufenaufruf.
    #[test]
    fn live_wert_trifft_nur_die_gebaute_revision() {
        let mut kanal = KanalFolge::default();
        assert!(
            kanal
                .setze(
                    Effektfolge::vorbereiten(
                        &[hochpass("hp", 1_000.0)],
                        48_000,
                        120.0,
                        1,
                        Arc::default()
                    )
                    .unwrap()
                )
                .is_none()
        );
        for _ in 0..4_800 {
            kanal.schritt(0.5, 0.5);
        }
        let nass = kanal.schritt(0.5, 0.5).0;
        assert!(
            nass.abs() < 0.01,
            "Kontrolle: der Hochpass ist nass ({nass})"
        );
        kanal.live_wert(2, 0, LIVE_MIX, 0.0, true);
        for _ in 0..4_800 {
            kanal.schritt(0.5, 0.5);
        }
        assert!(
            kanal.schritt(0.5, 0.5).0.abs() < 0.01,
            "eine fremde Revision ändert nichts"
        );
        crate::haufenzaehler::nullen();
        kanal.live_wert(1, 0, LIVE_MIX, 0.0, true);
        let mut vorher = kanal.schritt(0.5, 0.5).0;
        let mut groesster = 0.0f32;
        for _ in 0..4_800 {
            let y = kanal.schritt(0.5, 0.5).0;
            groesster = groesster.max((y - vorher).abs());
            vorher = y;
        }
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
        assert!(groesster < 0.01, "der Mix springt um {groesster}");
        assert_eq!(kanal.schritt(0.5, 0.5).0.to_bits(), 0.5f32.to_bits());
    }

    /// Was nicht klingt (ausgeschaltet, umgangen, ohne Mischung), und der Hall werden nicht gefragt.
    #[test]
    fn echozeit_mehr_als_null_und_hoechstens_zwei_sekunden() {
        let mit = |beats: f64| {
            let mut e = echo("zeit");
            e.beats = beats;
            e
        };
        assert!(pruefe_echozeit(&[mit(0.0)], 120.0).is_err(), "null Beats");
        assert!(
            pruefe_echozeit(&[mit(4.0)], 120.0).is_ok(),
            "genau zwei Sekunden"
        );
        assert!(
            pruefe_echozeit(&[mit(4.01)], 120.0).is_err(),
            "über zwei Sekunden"
        );
        assert!(
            pruefe_echozeit(&[mit(8.0)], 300.0).is_ok(),
            "acht Beats bei 300 BPM"
        );
        assert!(pruefe_echozeit(&[mit(0.5)], 0.0).is_err(), "ohne Tempo");
        for stumm in [
            Effect {
                enabled: false,
                ..mit(0.0)
            },
            Effect {
                bypassed: true,
                ..mit(0.0)
            },
            Effect {
                mix: 0.0,
                ..mit(9.0)
            },
            Effect {
                kind: crate::projekt::EffectKind::Hall,
                ..mit(0.0)
            },
        ] {
            assert!(pruefe_echozeit(&[stumm], 120.0).is_ok());
        }
    }
}
