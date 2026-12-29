//! Klangvertrag des Live-Sequenzers: Eine Spur kann ein Projekt nicht stumm machen.
//!
//! `bereinige` nimmt das Projekt, wie es gespeichert ist, und korrigiert je Spur,
//! was der Live-Stimmenkanal nicht abnehmen kann: eine fremde Kennung an einer
//! Gerätestimme, einen Wert ausserhalb der Tafel, einen unbekannten Klangparameter,
//! Pan, Trim, eine andere Grundnote oder Stimmenzahl, Glide bei Poly, einen
//! unbekannten Klang, eine fehlende Samplequelle. Jede Korrektur trägt einen
//! Hinweis mit Satz — still anders gespielt wird nichts.
//!
//! Die gespeicherte Datei ändert sich dadurch nie: Das Klangladen spielt die Kopie,
//! das Schreiben meldet die Hinweise. Was das Ganze betrifft (Projekt nicht lesbar,
//! kein Sequenzer, Muster fehlt, Tempo oder Sequenzerpegel ausserhalb, Spurgrenze),
//! bleibt eine Absage des Klangladens.

use std::borrow::Cow;

use serde::Serialize;
use serde_json::Value;

use super::geraete::material;
use super::{Instrument, Project, Source, Track, TrackContent, VoiceMode};
use crate::audio::geraete::{ist_material, param_index, wert_pruefen};
use crate::audio::{KlangParam, Klangart, SampleAusschnitt};
use crate::deck::DeckId;

/// Grundnote des Live-Quellvertrags (`seq_klangladen.rs`).
pub const GRUNDNOTE: u8 = 36;
/// Stimmen einer Poly-Spur.
pub const POLY_STIMMEN: u16 = 32;
/// Stimmen einer Mono- oder Legato-Spur.
pub const MONO_STIMMEN: u16 = 1;
/// Längstes Glide, das jede Rate als `u32`-Frames trägt (192 kHz: 11,52 Mio.).
const GLEITEN_MAX_MS: f64 = 60_000.0;
/// Pegel einer stummen Spur: der Boden des Stimmenkanals.
const STUMM_DB: f64 = crate::audio::STIMME_MIN_DB as f64;
/// Sampletonhöhe in Halbtönen, wie sie das Klangladen annimmt.
const TONHOEHE_MAX: f64 = 24.0;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct KlangHinweis {
    /// Spur ab 1, gezählt wie im Rack (die Instrumentspuren des Besitzers).
    pub spur: usize,
    pub track_id: String,
    /// `fremderRegler`, `wertKorrigiert`, `ignoriert`, `grundnote`,
    /// `stimmen`, `gleiten`, `unbekannterKlang` oder `quelle`.
    pub art: &'static str,
    pub satz: String,
}

impl KlangHinweis {
    /// Der Satz, wie ihn `Klangstand.hinweise` und die Antwort tragen.
    pub fn text(&self) -> String {
        format!("Spur {}: {}", self.spur, self.satz)
    }
}

/// Das Projekt, wie es der Live-Sequenzer an `deck` (global: `None`) laden kann,
/// und je Korrektur ein Hinweis.
pub fn bereinige(projekt: &Project, deck: Option<DeckId>) -> (Cow<'_, Project>, Vec<KlangHinweis>) {
    let (kopien, hinweise) = befunde(projekt, deck);
    if kopien.is_empty() {
        return (Cow::Borrowed(projekt), hinweise);
    }
    let mut neu = projekt.clone();
    for (index, kopie) in kopien {
        if let Some(ziel) = neu.tracks.get_mut(index) {
            *ziel = kopie;
        }
    }
    (Cow::Owned(neu), hinweise)
}

/// Die Spur, wie der Klangkern ihre Geräteregler lädt: nur der Parameterteil des Vertrags,
/// für eine Gerätestimme. Eine fremde Kennung und ein Wert, der keine Zahl ist, fallen weg (es
/// gilt die Vorgabe), ein Wert ausserhalb der Tafel wird begrenzt oder gerastet — dieselbe
/// Prüfung wie [`bereinige`], ohne die Hinweise und ohne die Korrekturen, die nur der
/// Live-Stimmenkanal braucht (Mute, Solo, Pan, Trim, Grundnote, Stimmenzahl: der Offline-Kanal
/// rechnet sie echt).
///
/// Der Offline-Zwilling (`audio/mustervorhoeren.rs`) lädt damit dieselben Werte wie das
/// Klangladen; die Hinweise dazu nennt schon das Schreiben des Projekts (`klangHinweise`).
pub fn geraetespur_bereinigt(track: &Track) -> Cow<'_, Track> {
    let TrackContent::Instrument { instrument: ins } = &track.content else {
        return Cow::Borrowed(track);
    };
    let Some(art @ Klangart::Geraet(_)) = Klangart::von_name(&ins.name) else {
        return Cow::Borrowed(track);
    };
    let mut kopie: Option<Track> = None;
    for (kennung, wert) in &ins.parameters {
        let Some((_, _, neu)) = pruefe_parameter(art, ins, kennung, wert) else {
            continue;
        };
        let ziel = kopie.get_or_insert_with(|| track.clone());
        if let TrackContent::Instrument { instrument } = &mut ziel.content {
            match neu {
                Some(neu) => {
                    instrument.parameters.insert(kennung.clone(), neu);
                }
                None => {
                    instrument.parameters.remove(kennung);
                }
            }
        }
    }
    kopie.map_or(Cow::Borrowed(track), Cow::Owned)
}

/// Die Hinweise aller Sequenzer eines Projekts (global und je Deck), für die
/// Antwort beim Schreiben. Prüft nur, ohne Projektkopie.
pub fn hinweise_aller(projekt: &Project) -> Vec<KlangHinweis> {
    let mut alle = befunde(projekt, None).1;
    for d in projekt.decks.iter().filter(|d| d.sequencer.is_some()) {
        if let Some(deck) = DeckId::neu(d.address) {
            alle.extend(befunde(projekt, Some(deck)).1);
        }
    }
    alle
}

/// Je befundener Spur ihre korrigierte Kopie (mit ihrem Index in
/// `projekt.tracks`) und alle Hinweise in Spurreihenfolge.
fn befunde(projekt: &Project, deck: Option<DeckId>) -> (Vec<(usize, Track)>, Vec<KlangHinweis>) {
    let Some(spuren) = besitzerspuren(projekt, deck) else {
        // Ohne Besitzer oder mit fehlender Spur sagt das Klangladen selbst ab.
        return (Vec::new(), Vec::new());
    };
    let mut hinweise = Vec::new();
    let mut kopien = Vec::new();
    for (nr, (index, track)) in spuren.into_iter().enumerate() {
        let mut befund = Befund {
            spur: nr + 1,
            original: track,
            kopie: None,
            hinweise: Vec::new(),
        };
        pruefe_spur(&mut befund, &projekt.sources);
        hinweise.append(&mut befund.hinweise);
        if let Some(kopie) = befund.kopie {
            kopien.push((index, kopie));
        }
    }
    (kopien, hinweise)
}

/// Die Instrumentspuren des Besitzers in Rack-Reihenfolge, je mit ihrem Index
/// in `projekt.tracks`. `None`, wenn der Besitzer oder eine Spur fehlt.
fn besitzerspuren(projekt: &Project, deck: Option<DeckId>) -> Option<Vec<(usize, &Track)>> {
    let ids = match deck {
        None => &projekt.global_sequencer.as_ref()?.track_ids,
        Some(deck) => {
            &projekt
                .decks
                .iter()
                .find(|d| usize::from(d.address) == deck.index())?
                .track_ids
        }
    };
    let mut spuren = Vec::with_capacity(ids.len());
    for id in ids {
        let index = projekt.tracks.iter().position(|t| &t.id == id)?;
        let track = projekt.tracks.get(index)?;
        if matches!(track.content, TrackContent::Instrument { .. }) {
            spuren.push((index, track));
        }
    }
    Some(spuren)
}

struct Befund<'a> {
    spur: usize,
    original: &'a Track,
    kopie: Option<Track>,
    hinweise: Vec<KlangHinweis>,
}

impl Befund<'_> {
    fn melde(&mut self, art: &'static str, satz: String) -> &mut Track {
        self.hinweise.push(KlangHinweis {
            spur: self.spur,
            track_id: self.original.id.0.clone(),
            art,
            satz,
        });
        let original = self.original;
        self.kopie.get_or_insert_with(|| original.clone())
    }

    /// Wie `melde`, gibt aber das Instrument der Kopie.
    fn instrument(&mut self, art: &'static str, satz: String) -> Option<&mut Instrument> {
        match &mut self.melde(art, satz).content {
            TrackContent::Instrument { instrument } => Some(instrument),
            _ => None,
        }
    }
}

fn pruefe_spur(b: &mut Befund<'_>, quellen: &[Source]) {
    let original = b.original;
    let TrackContent::Instrument { instrument: ins } = &original.content else {
        return;
    };
    // Klang: ein unbekannter Name lädt als `stumm`, mit allen Reglern weg.
    let art = match Klangart::von_name(&ins.name) {
        Some(art) => Some(art),
        None => {
            let satz = format!("unbekannter Klang „{}“; die Spur bleibt still.", ins.name);
            if let Some(i) = b.instrument("unbekannterKlang", satz) {
                i.name = "stumm".into();
                i.parameters.clear();
            }
            None
        }
    };
    if ins.root_note != GRUNDNOTE {
        let satz = format!(
            "Grundnote {} gilt live nicht; die Spur spielt mit {GRUNDNOTE}.",
            ins.root_note
        );
        if let Some(i) = b.instrument("grundnote", satz) {
            i.root_note = GRUNDNOTE;
        }
    }
    let stimmen = if ins.voice_mode == VoiceMode::Poly {
        POLY_STIMMEN
    } else {
        MONO_STIMMEN
    };
    if ins.voice_limit != stimmen {
        let satz = format!(
            "{} Stimmen gelten live nicht; die Spur spielt mit {stimmen}.",
            ins.voice_limit
        );
        if let Some(i) = b.instrument("stimmen", satz) {
            i.voice_limit = stimmen;
        }
    }
    if ins.voice_mode == VoiceMode::Poly && ins.glide_ms != 0.0 {
        let satz = "Glide gilt nicht für Poly; die Spur spielt ohne Glide.".to_string();
        if let Some(i) = b.instrument("gleiten", satz) {
            i.glide_ms = 0.0;
        }
    } else if !(0.0..=GLEITEN_MAX_MS).contains(&ins.glide_ms) {
        let neu = if ins.glide_ms.is_finite() {
            ins.glide_ms.clamp(0.0, GLEITEN_MAX_MS)
        } else {
            0.0
        };
        let satz = format!("Glide auf {neu} ms begrenzt.");
        if let Some(i) = b.instrument("gleiten", satz) {
            i.glide_ms = neu;
        }
    }
    if let Some(art) = art {
        for (kennung, wert) in &ins.parameters {
            let Some((was, satz, neu)) = pruefe_parameter(art, ins, kennung, wert) else {
                continue;
            };
            if let Some(i) = b.instrument(was, satz) {
                match neu {
                    Some(neu) => {
                        i.parameters.insert(kennung.clone(), neu);
                    }
                    None => {
                        i.parameters.remove(kennung);
                    }
                }
            }
        }
    }
    pruefe_kanal(b);
    if let Some(id) = &ins.sample_source_id
        && !quellen
            .iter()
            .any(|s| &s.id == id && !s.location.is_empty())
    {
        let t = b.melde(
            "quelle",
            "Die Samplequelle fehlt; die Spur bleibt still.".into(),
        );
        // Ein Gerät, das eine Aufnahme liest, ist ohne sie von selbst still; sein Pegel bleibt, wie er steht.
        if !material::liest_material(ins) {
            t.channel.gain_db = STUMM_DB;
        }
        if let TrackContent::Instrument { instrument } = &mut t.content {
            instrument.sample_source_id = None;
            instrument.parameters.remove(material::AUSSCHNITT);
            instrument.parameters.remove(material::SCHNIPSEL);
        }
    }
}

/// Ein Parameter der Spur gegen ihre Klangart: `None`, wenn er so lädt;
/// sonst Art, Satz und der neue Wert (`None`: der Regler fällt weg).
fn pruefe_parameter(
    art: Klangart,
    ins: &Instrument,
    kennung: &str,
    wert: &Value,
) -> Option<(&'static str, String, Option<Value>)> {
    if let Klangart::Geraet(g) = art {
        if ist_material(g, kennung) {
            return pruefe_material(ins, kennung, wert);
        }
        if param_index(g, kennung).is_none() {
            let satz = format!(
                "„{kennung}“ gehört nicht zur Klangart {}; der Regler wird nicht geladen.",
                g.name()
            );
            return Some(("fremderRegler", satz, None));
        }
        let Some(zahl) = wert.as_f64() else {
            let satz = format!("„{kennung}“ ist keine Zahl; es gilt die Vorgabe.");
            return Some(("wertKorrigiert", satz, None));
        };
        return match wert_pruefen(g, kennung, zahl) {
            Ok((_, _, None)) => None,
            Ok((_, gueltig, Some(satz))) => Some((
                "wertKorrigiert",
                satz,
                Some(Value::from(f64::from(gueltig))),
            )),
            Err(satz) => Some((
                "wertKorrigiert",
                format!("{satz} Es gilt die Vorgabe."),
                None,
            )),
        };
    }
    if KlangParam::von_name(kennung).is_some() {
        let endlich = wert
            .as_f64()
            .is_some_and(|v| v.is_finite() && (v as f32).is_finite());
        return (!endlich).then(|| {
            let satz = format!("„{kennung}“ ist keine endliche Zahl; es gilt die Vorgabe.");
            ("wertKorrigiert", satz, None)
        });
    }
    match kennung {
        "presetId" => None,
        "sustain" => (!wert.is_boolean()).then(|| {
            (
                "wertKorrigiert",
                "sustain ist kein Wahrheitswert; die Spur hält nicht.".to_string(),
                None,
            )
        }),
        "sampleTonhoehe" => match wert.as_f64() {
            Some(v) if (-TONHOEHE_MAX..=TONHOEHE_MAX).contains(&v) => None,
            Some(v) if v.is_finite() => Some((
                "wertKorrigiert",
                "Sampletonhöhe auf ±24 Halbtöne begrenzt.".to_string(),
                Some(Value::from(v.clamp(-TONHOEHE_MAX, TONHOEHE_MAX))),
            )),
            _ => Some((
                "wertKorrigiert",
                "Sampletonhöhe ist keine Zahl; es gilt die Originallage.".to_string(),
                None,
            )),
        },
        material::AUSSCHNITT => pruefe_material(ins, kennung, wert),
        _ => {
            let satz = format!("unbekannter Klangparameter „{kennung}“; er wird nicht geladen.");
            Some(("fremderRegler", satz, None))
        }
    }
}

/// Fenster und Schnipselgrenzen einer Aufnahme; die Grenzen gibt es nur an einem Gerät, das sie liest.
fn pruefe_material(
    ins: &Instrument,
    kennung: &str,
    wert: &Value,
) -> Option<(&'static str, String, Option<Value>)> {
    if wert.is_null() {
        return None;
    }
    if kennung == material::SCHNIPSEL {
        return material::liste(wert).is_none().then(|| {
            (
                "wertKorrigiert",
                "Die Schnipselgrenzen sind nicht lesbar; die Aufnahme bleibt an einem Stück."
                    .to_string(),
                None,
            )
        });
    }
    if ins.sample_source_id.is_none() {
        return Some((
            "quelle",
            "Ein Sampleausschnitt ohne Samplequelle wird nicht geladen.".to_string(),
            None,
        ));
    }
    serde_json::from_value::<SampleAusschnitt>(wert.clone())
        .err()
        .map(|e| {
            (
                "wertKorrigiert",
                format!("ungültiger Sampleausschnitt ({e}); die Spur spielt das ganze Sample."),
                None,
            )
        })
}

/// Der Stimmenkanal der Spur.
fn pruefe_kanal(b: &mut Befund<'_>) {
    let original = b.original;
    let k = &original.channel;
    let gain = klemme(
        k.gain_db,
        STUMM_DB,
        f64::from(crate::audio::STIMME_MAX_DB),
        0.0,
    );
    let eq = k.eq.map(|v| klemme(v, 0.0, 1.0, 0.5));
    let position = klemme(k.filter.position, -1.0, 1.0, 0.0);
    let guete = klemme(
        k.filter.resonance,
        f64::from(crate::audio::dsp::Q_MIN),
        f64::from(crate::audio::dsp::Q_MAX),
        0.707,
    );
    let send = klemme(k.effect_send, 0.0, 1.0, 1.0);
    let pan = klemme(k.pan, -1.0, 1.0, 0.0);
    let trim = k.trim_db;
    if gain != k.gain_db {
        b.melde("wertKorrigiert", format!("Pegel auf {gain} dB begrenzt."))
            .channel
            .gain_db = gain;
    }
    if eq != k.eq {
        b.melde("wertKorrigiert", "EQ auf 0 bis 1 begrenzt.".into())
            .channel
            .eq = eq;
    }
    if position != k.filter.position || guete != k.filter.resonance {
        let t = b.melde(
            "wertKorrigiert",
            "Filter auf seinen Bereich begrenzt.".into(),
        );
        t.channel.filter.position = position;
        t.channel.filter.resonance = guete;
    }
    if send != k.effect_send {
        b.melde("wertKorrigiert", "Send auf 0 bis 1 begrenzt.".into())
            .channel
            .effect_send = send;
    }
    if pan != k.pan {
        b.melde(
            "wertKorrigiert",
            format!("Pan auf {pan} begrenzt (−1 bis 1)."),
        )
        .channel
        .pan = pan;
    }
    if trim != 0.0 {
        b.melde(
            "ignoriert",
            "Trim gilt im Live-Stimmenkanal nicht; die Spur spielt ohne Trim.".into(),
        )
        .channel
        .trim_db = 0.0;
    }
}

fn klemme(wert: f64, min: f64, max: f64, vorgabe: f64) -> f64 {
    if wert.is_finite() {
        wert.clamp(min, max)
    } else {
        vorgabe
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn projekt() -> Project {
        crate::projekt::migration::migrate(
            &json!({
                "bpm":120.0,"laeuft":false,"stimmen":4,
                "muster":[[true],[],[],[true]]
            }),
            "klangvertrag-test",
        )
        .unwrap()
    }

    fn instrument(p: &mut Project, i: usize) -> &mut Instrument {
        match &mut p.tracks[i].content {
            TrackContent::Instrument { instrument } => instrument,
            _ => panic!("Instrument"),
        }
    }

    #[test]
    fn ohne_befund_keine_kopie() {
        let p = projekt();
        let (bereinigt, hinweise) = bereinige(&p, None);
        assert!(matches!(bereinigt, Cow::Borrowed(_)), "keine Kopie");
        assert!(hinweise.is_empty(), "{hinweise:?}");
        let mut q = projekt();
        q.tracks[2].channel.trim_db = 2.0;
        let (bereinigt, hinweise) = bereinige(&q, None);
        assert!(matches!(bereinigt, Cow::Owned(_)));
        assert_eq!(hinweise.len(), 1);
        assert_eq!(hinweise[0].art, "ignoriert");
        assert_eq!(hinweise[0].spur, 3);
        assert_eq!(bereinigt.tracks[2].channel.trim_db, 0.0);
        assert_eq!(q.tracks[2].channel.trim_db, 2.0, "das Original bleibt");
        let mut r = projekt();
        r.tracks[1].channel.mute = true;
        r.tracks[2].channel.solo = true;
        let (bereinigt, hinweise) = bereinige(&r, None);
        assert!(matches!(bereinigt, Cow::Borrowed(_)), "{hinweise:?}");
        assert!(bereinigt.tracks[1].channel.mute && bereinigt.tracks[2].channel.solo);
    }

    /// Jede Korrektur der alten Klangarten hat ihren Hinweis, und nur die
    /// befundene Spur ändert sich.
    #[test]
    fn jede_korrektur_hat_einen_hinweis() {
        let mut p = projekt();
        let i = instrument(&mut p, 0);
        i.root_note = 48;
        i.voice_mode = VoiceMode::Poly;
        i.voice_limit = 8;
        i.glide_ms = 20.0;
        i.parameters.insert("gibtsNicht".into(), json!(1));
        i.parameters.insert("guete".into(), json!("keine Zahl"));
        i.parameters.insert("sampleTonhoehe".into(), json!(30.0));
        i.parameters.insert("sustain".into(), json!("ja"));
        p.tracks[0].channel.pan = 0.3;
        p.tracks[0].channel.trim_db = 2.0;
        p.tracks[0].channel.gain_db = 12.0;
        instrument(&mut p, 1).name = "gibtsauchnicht".into();
        let (b, hinweise) = bereinige(&p, None);
        let arten: Vec<(usize, &str)> = hinweise.iter().map(|h| (h.spur, h.art)).collect();
        assert_eq!(
            arten,
            vec![
                (1, "grundnote"),
                (1, "stimmen"),
                (1, "gleiten"),
                (1, "fremderRegler"),
                (1, "wertKorrigiert"),
                (1, "wertKorrigiert"),
                (1, "wertKorrigiert"),
                (1, "wertKorrigiert"),
                (1, "ignoriert"),
                (2, "unbekannterKlang"),
            ],
            "{hinweise:#?}"
        );
        let TrackContent::Instrument { instrument: e } = &b.tracks[0].content else {
            panic!("Instrument");
        };
        assert_eq!((e.root_note, e.voice_limit, e.glide_ms), (36, 32, 0.0));
        assert!(!e.parameters.contains_key("gibtsNicht"));
        assert!(!e.parameters.contains_key("guete"));
        assert!(!e.parameters.contains_key("sustain"));
        assert_eq!(e.parameters["sampleTonhoehe"], json!(24.0));
        let k = &b.tracks[0].channel;
        assert_eq!((k.pan, k.trim_db, k.gain_db), (0.3, 0.0, 6.0));
        let TrackContent::Instrument { instrument: z } = &b.tracks[1].content else {
            panic!("Instrument");
        };
        assert_eq!(z.name, "stumm");
        assert_eq!(b.tracks[2], p.tracks[2], "unbefundene Spuren bleiben");
        assert_eq!(b.tracks[3], p.tracks[3]);
        assert!(hinweise[0].text().starts_with("Spur 1: Grundnote 48"));
    }

    /// Gerätespuren: fremde Kennung und alter Reglername fallen weg, ein Wert
    /// ausserhalb wird begrenzt, ein Wert ohne Zahl geht auf die Vorgabe.
    #[test]
    fn geraetespuren_behalten_nur_ihre_tafel() {
        let mut p = projekt();
        crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
            0x4f2a_9c1e,
        )
        .expect("Kerberos angelegt");
        assert!(
            matches!(bereinige(&p, None).0, Cow::Borrowed(_)),
            "ein frischer Kerberos hat keinen Befund"
        );
        let kick = instrument(&mut p, 4);
        kick.parameters.insert("kick.gibtsNicht".into(), json!(1));
        kick.parameters.insert("abfall".into(), json!(0.4));
        kick.parameters.insert("kick.tuneHz".into(), json!(99_999));
        kick.parameters
            .insert("drum.decayT60Seconds".into(), json!("lang"));
        let (b, hinweise) = bereinige(&p, None);
        let arten: Vec<&str> = hinweise.iter().map(|h| h.art).collect();
        assert_eq!(
            arten,
            vec![
                "fremderRegler",
                "wertKorrigiert",
                "fremderRegler",
                "wertKorrigiert"
            ],
            "{hinweise:#?}"
        );
        assert!(hinweise.iter().all(|h| h.spur == 5));
        let TrackContent::Instrument { instrument: e } = &b.tracks[4].content else {
            panic!("Instrument");
        };
        let stimme = crate::audio::geraete::GeraeteStimme::DrumKick;
        let tafel = crate::audio::geraete::tafel(stimme);
        let tune = &tafel[usize::from(param_index(stimme, "kick.tuneHz").unwrap())];
        assert_eq!(e.parameters["kick.tuneHz"], json!(tune.max));
        assert!(!e.parameters.contains_key("drum.decayT60Seconds"));
        assert!(!e.parameters.contains_key("abfall"));
        assert!(!e.parameters.contains_key("kick.gibtsNicht"));
        // Der Laufzeitblock lädt jetzt ohne Absage.
        crate::audio::geraete::werte_aus_parametern(stimme, &e.parameters)
            .expect("die bereinigte Spur lädt");
        // Kontrolle: das Original hätte abgesagt.
        let TrackContent::Instrument { instrument: o } = &p.tracks[4].content else {
            panic!("Instrument");
        };
        assert!(crate::audio::geraete::werte_aus_parametern(stimme, &o.parameters).is_err());
    }

    /// Die Antwort beim Schreiben sammelt die Hinweise aller Sequenzer, auch die eines
    /// Decks.
    #[test]
    fn hinweise_aller_sequenzer_auch_eines_decks() {
        let mut p = crate::projekt::migration::migrate(
            &json!({
                "decks":[{"deck":"a","inhalt":"sequenzer","sequenzer":{
                    "bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[],[],[],[true]]
                }}]
            }),
            "klangvertrag-deck",
        )
        .unwrap();
        assert!(hinweise_aller(&p).is_empty());
        let erste = p.decks[0].track_ids[0].clone();
        p.tracks
            .iter_mut()
            .find(|t| t.id == erste)
            .unwrap()
            .channel
            .trim_db = 3.0;
        let h = hinweise_aller(&p);
        assert!(
            !h.is_empty() && h.iter().all(|x| x.spur == 1 && x.art == "ignoriert"),
            "{h:?}"
        );
        assert_eq!(h[0].track_id, erste.0);
        let (b, _) = bereinige(&p, Some(DeckId::A));
        assert!(matches!(b, Cow::Owned(_)));
    }

    /// Eine fehlende Samplequelle macht die Spur still, nicht das Projekt.
    #[test]
    fn eine_fehlende_quelle_macht_nur_die_spur_still() {
        let mut p = projekt();
        let i = instrument(&mut p, 3);
        i.sample_source_id = Some(crate::projekt::ObjectId("gibt-es-nicht".into()));
        i.parameters.insert(
            "sampleAusschnitt".into(),
            json!({"startFrame":0,"endFrame":10}),
        );
        let (b, hinweise) = bereinige(&p, None);
        assert!(hinweise.iter().any(|h| h.art == "quelle"), "{hinweise:?}");
        let TrackContent::Instrument { instrument: e } = &b.tracks[3].content else {
            panic!("Instrument");
        };
        assert!(e.sample_source_id.is_none());
        assert!(!e.parameters.contains_key("sampleAusschnitt"));
        assert_eq!(b.tracks[3].channel.gain_db, STUMM_DB);
    }
}
