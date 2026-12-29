//! Geschlossene, typisierte Parameter fuer die Schnitt-Inserts.
//!
//! `Effect.parameters` bleibt als JSON-Objekt gespeichert, damit das
//! Projektformat abwaertskompatibel bleibt. Fuer neue Effektarten wird das
//! Objekt hier vollstaendig und ohne unbekannte Schluessel validiert.

use super::spureffekte::{self, spurtafel};
use super::{Effect, EffectKind, ObjectId, Parameters};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterEffektModus {
    Lowpass,
    Highpass,
    Bandpass,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilterEffektParameter {
    pub mode: FilterEffektModus,
    pub cutoff_hz: f64,
    pub resonance_q: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SaettigungsEffektParameter {
    pub drive_db: f64,
    /// Neue Effekte setzen 2.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fassung: Option<u8>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KompressorEffektParameter {
    pub threshold_dbfs: f64,
    pub ratio: f64,
    pub attack_ms: f64,
    pub release_ms: f64,
    pub knee_db: f64,
    pub makeup_db: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sidechain_track_id: Option<ObjectId>,
}

/// Die Verzerrerkette: acht benannte Regler.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VerzerrerEffektParameter {
    pub split_hz: f64,
    pub body_db: f64,
    pub bite_hz: f64,
    pub distortion_db: f64,
    pub hardness: f64,
    pub asymmetry: f64,
    pub tone_hz: f64,
    pub tightness: f64,
}

impl VerzerrerEffektParameter {
    /// Schlüssel und Wert je Regler in der Reihenfolge von [`VERZERRER_REGLER`]; der Kanal baut die Kette danach.
    pub fn werte(&self) -> [(&'static str, f64); 8] {
        [
            ("splitHz", self.split_hz),
            ("bodyDb", self.body_db),
            ("biteHz", self.bite_hz),
            ("distortionDb", self.distortion_db),
            ("hardness", self.hardness),
            ("asymmetry", self.asymmetry),
            ("toneHz", self.tone_hz),
            ("tightness", self.tightness),
        ]
    }
}

/// Die Regler der Verzerrerkette im Projekt: Schlüssel, Untergrenze, Obergrenze, Vorgabe. Dieselben Zahlen wie die
/// Tafel der Kette (`audio::dsp::verzerrerkette::PARAMETERS`, f32), ein Test dort hält beide gleich. Untergrenze
/// 20 Hz bei Körpergrenze und Biss heisst „aus“, −60 dB beim Körper heisst „aus“.
pub const VERZERRER_REGLER: [(&str, f64, f64, f64); 8] = [
    ("splitHz", 20.0, 300.0, 150.0),
    ("bodyDb", -60.0, 6.0, 0.0),
    ("biteHz", 20.0, 900.0, 500.0),
    ("distortionDb", 0.0, 40.0, 24.0),
    ("hardness", 0.0, 1.0, 0.25),
    ("asymmetry", 0.0, 0.5, 0.15),
    ("toneHz", 2_000.0, 16_000.0, 6_500.0),
    ("tightness", 0.0, 1.0, 0.5),
];

/// Welche Bewegung. `tremolo` heisst in der Oberfläche „Schweben“: Breite 0 ist Tremolo, Breite 1 Autopan.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum BewegungsEffektModus {
    Chorus,
    Ensemble,
    Phaser,
    Flanger,
    Tremolo,
}

/// Der Effekt „Bewegung“; die Mischung ist `Effect.mix`. `mode` und `stages` sind Bau, die übrigen fünf gleiten
/// live.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BewegungsEffektParameter {
    pub mode: BewegungsEffektModus,
    /// Chorus: 1 = I, 2 = II, 3 = I + II. Phaser: 4, 6, 8, 10 oder 12 Allpässe. Bei den übrigen Arten ohne Wirkung.
    pub stages: u8,
    /// Umläufe je Sekunde, solange `rate_beats` null ist.
    pub rate_hz: f64,
    /// Dauer eines Umlaufs in Schlägen; 0 heisst frei in Hz.
    pub rate_beats: f64,
    pub depth: f64,
    /// Versatz der rechten Seite: 0 beide Seiten gleich, 1 so weit auseinander wie möglich.
    pub width: f64,
    /// Chorus und Ensemble: dunkel bis hell. Phaser und Flanger: Rückkopplung, −1 bis 1. Schweben: gezupft bis Stufe.
    pub color: f64,
}

impl BewegungsEffektParameter {
    /// Schlüssel und Wert je Regler in der Reihenfolge von [`BEWEGUNG_REGLER`].
    pub fn werte(&self) -> [(&'static str, f64); 5] {
        [
            ("rateHz", self.rate_hz),
            ("rateBeats", self.rate_beats),
            ("depth", self.depth),
            ("width", self.width),
            ("color", self.color),
        ]
    }

    /// Ob `stages` zur Art passt.
    pub fn stufen_passen(&self) -> bool {
        match self.mode {
            BewegungsEffektModus::Chorus => (1..=3).contains(&self.stages),
            BewegungsEffektModus::Phaser => matches!(self.stages, 4 | 6 | 8 | 10 | 12),
            _ => (1..=12).contains(&self.stages),
        }
    }
}

/// Die Regler der Bewegung im Projekt: Schlüssel, Untergrenze, Obergrenze, Vorgabe (Chorus II).
pub const BEWEGUNG_REGLER: [(&str, f64, f64, f64); 5] = [
    ("rateHz", 0.02, 10.0, 0.863),
    ("rateBeats", 0.0, 64.0, 0.0),
    ("depth", 0.0, 1.0, 1.0),
    ("width", 0.0, 1.0, 1.0),
    ("color", -1.0, 1.0, 0.0),
];
/// Kürzer als ein Sechzehntel läuft kein Umlauf im Takt.
pub const BEWEGUNG_MIN_SCHLAEGE: f64 = 0.25;

/// Die meisten Schritte eines Takttors.
pub const TOR_SCHRITTE_MAX: usize = 32;

/// Ein Schritt des Takttors: Höhe (0 zu, 1 ganz offen), Länge als Anteil des Schritts und Bindung in den nächsten.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakttorSchritt {
    pub level: f64,
    pub length: f64,
    pub tie: bool,
}

/// Der Effekt „Takttor“. `source_track_id` nennt die Spur, deren Anschläge statt der Schritte öffnen;
/// `source_voice` ist ihre Stimme im laufenden Sequenzer und steht nur in der Folge, nie im gesicherten Projekt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TakttorEffektParameter {
    pub steps: Vec<TakttorSchritt>,
    /// So viele Schritte laufen, 1 bis 32; auch ungerade.
    pub step_count: u8,
    /// Dauer eines Schritts in Schlägen: 1/4 ist das Sechzehntel.
    pub step_beats: f64,
    pub depth: f64,
    pub open_ms: f64,
    pub close_ms: f64,
    /// „Glanz“: um so viele Oktaven schliesst zugleich ein Tiefpass.
    pub gloss: f64,
    /// So lange öffnet ein Anschlag der anderen Spur.
    pub hold_beats: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_track_id: Option<ObjectId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_voice: Option<u8>,
}

/// Die Zahlen des Takttors: Schlüssel, Untergrenze, Obergrenze, Vorgabe. `depth` teilt sich Name und Bereich mit der
/// Bewegung.
pub const TOR_REGLER: [(&str, f64, f64, f64); 7] = [
    ("stepCount", 1.0, TOR_SCHRITTE_MAX as f64, 16.0),
    ("stepBeats", 0.0625, 4.0, 0.25),
    ("depth", 0.0, 1.0, 1.0),
    ("openMs", 1.0, 20.0, 3.0),
    ("closeMs", 5.0, 200.0, 25.0),
    ("gloss", 0.0, 4.0, 0.0),
    ("holdBeats", 0.0625, 4.0, 0.25),
];

fn tor_bereich(parameter: &str) -> Option<(f64, f64)> {
    TOR_REGLER
        .iter()
        .find(|(name, ..)| *name == parameter)
        .map(|&(_, min, max, _)| (min, max))
}

impl TakttorEffektParameter {
    /// Schlüssel und Wert je Zahl in der Reihenfolge von [`TOR_REGLER`].
    pub fn werte(&self) -> [(&'static str, f64); 7] {
        [
            ("stepCount", f64::from(self.step_count)),
            ("stepBeats", self.step_beats),
            ("depth", self.depth),
            ("openMs", self.open_ms),
            ("closeMs", self.close_ms),
            ("gloss", self.gloss),
            ("holdBeats", self.hold_beats),
        ]
    }
}

/// Löst die Spur eines Takttors in ihre Stimme auf: `stimme_von` nennt den Platz einer Spur in der Folge, die
/// gerade gebaut wird — live die Stimme, im Render der Platz des Instruments. Gibt es die Spur dort nicht, fällt die
/// Stimme weg, und das Tor folgt seinen Schritten.
pub fn loese_torquelle(effect: &mut Effect, stimme_von: impl Fn(&str) -> Option<usize>) {
    if effect.kind != EffectKind::Gate {
        return;
    }
    let stimme = effect
        .parameters
        .get("sourceTrackId")
        .and_then(Value::as_str)
        .and_then(stimme_von)
        .and_then(|i| u8::try_from(i).ok());
    match stimme {
        Some(i) => effect.parameters.insert("sourceVoice".into(), json!(i)),
        None => effect.parameters.remove("sourceVoice"),
    };
}

fn bewegung_bereich(parameter: &str) -> Option<(f64, f64)> {
    BEWEGUNG_REGLER
        .iter()
        .find(|(name, ..)| *name == parameter)
        .map(|&(_, min, max, _)| (min, max))
}

fn verzerrer_bereich(parameter: &str) -> Option<(f64, f64)> {
    VERZERRER_REGLER
        .iter()
        .find(|(name, ..)| *name == parameter)
        .map(|&(_, min, max, _)| (min, max))
}

/// Feste Skalen fuer Punktbahnen, Rhythmusplanung und den Worker.
pub fn klangparameter_bereich(parameter: &str) -> Option<(f64, f64)> {
    Some(match parameter {
        "mix" | "damping" => (0.0, 1.0),
        "cutoffHz" => (20.0, 20_000.0),
        "resonanceQ" => (0.5, 4.0),
        "driveDb" | "kneeDb" => (0.0, 24.0),
        "thresholdDbfs" => (-60.0, 0.0),
        "ratio" => (1.0, 20.0),
        "attackMs" => (0.1, 200.0),
        "releaseMs" => (1.0, 2_000.0),
        "makeupDb" => (-24.0, 24.0),
        other => {
            return verzerrer_bereich(other)
                .or_else(|| bewegung_bereich(other))
                .or_else(|| tor_bereich(other))
                .or_else(|| spureffekte::bereich(other));
        }
    })
}

pub fn automationsbereich(kind: EffectKind, parameter: &str) -> Option<(f64, f64)> {
    if parameter != "mix"
        && let Some(tafel) = spurtafel(kind)
    {
        return tafel
            .regler(parameter)
            .filter(|r| r.art.faehrt())
            .map(|r| (r.min, r.max));
    }
    let getragen = match parameter {
        "mix" => true,
        "damping" => matches!(kind, EffectKind::Echo | EffectKind::Hall),
        "cutoffHz" | "resonanceQ" => kind == EffectKind::Filter,
        "driveDb" => kind == EffectKind::Saturation,
        "thresholdDbfs" | "ratio" | "attackMs" | "releaseMs" | "kneeDb" | "makeupDb" => {
            kind == EffectKind::Compressor
        }
        // Die Periode in Schlägen ist eine Wahl (1/4, ein Takt …), keine Fahrt.
        "depth" => matches!(kind, EffectKind::Movement | EffectKind::Gate),
        "rateHz" | "width" | "color" => kind == EffectKind::Movement,
        // Schrittzahl, Schrittdauer und Haltezeit sind Wahlen, keine Fahrten.
        "openMs" | "closeMs" | "gloss" => kind == EffectKind::Gate,
        other => kind == EffectKind::DistortionChain && verzerrer_bereich(other).is_some(),
    };
    if getragen {
        klangparameter_bereich(parameter)
    } else {
        None
    }
}

pub fn default_effekt_parameter(kind: EffectKind) -> Parameters {
    let value = match kind {
        EffectKind::Filter => json!({
            "mode": "lowpass",
            "cutoffHz": 1_000.0,
            "resonanceQ": std::f64::consts::FRAC_1_SQRT_2
        }),
        EffectKind::Saturation => json!({ "driveDb": 0.0, "fassung": 2 }),
        EffectKind::Compressor => json!({
            "thresholdDbfs": -12.0,
            "ratio": 4.0,
            "attackMs": 10.0,
            "releaseMs": 100.0,
            "kneeDb": 6.0,
            "makeupDb": 0.0
        }),
        EffectKind::DistortionChain => Value::Object(
            VERZERRER_REGLER
                .iter()
                .map(|&(name, _, _, vorgabe)| (name.to_string(), json!(vorgabe)))
                .collect(),
        ),
        EffectKind::Movement => {
            let mut objekt: Map<String, Value> = BEWEGUNG_REGLER
                .iter()
                .map(|&(name, _, _, vorgabe)| (name.to_string(), json!(vorgabe)))
                .collect();
            objekt.insert("mode".into(), json!("chorus"));
            objekt.insert("stages".into(), json!(2));
            Value::Object(objekt)
        }
        EffectKind::Gate => {
            let mut objekt: Map<String, Value> = TOR_REGLER
                .iter()
                .map(|&(name, _, _, vorgabe)| (name.to_string(), json!(vorgabe)))
                .collect();
            objekt.insert("stepCount".into(), json!(16));
            objekt.insert(
                "steps".into(),
                (0..TOR_SCHRITTE_MAX)
                    .map(|i| json!({"level": if i % 2 == 0 { 1.0 } else { 0.0 }, "length": 0.6, "tie": false}))
                    .collect(),
            );
            Value::Object(objekt)
        }
        kind => Value::Object(spurtafel(kind).map_or_else(Map::new, spureffekte::vorgaben)),
    };
    value
        .as_object()
        .expect("Effektvorgaben sind Objekte")
        .iter()
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

pub fn pruefe_effekt_parameter(effect: &Effect) -> Result<(), String> {
    if !effect.kind.ist_vollsignal_insert() {
        return Ok(());
    }
    let value = Value::Object(
        effect
            .parameters
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    );
    match effect.kind {
        EffectKind::Filter => {
            let parameter: FilterEffektParameter = serde_json::from_value(value).map_err(|_| {
                format!(
                    "Filter {} hat unbekannte oder unvollstaendige Parameter",
                    effect.id.0
                )
            })?;
            if !(20.0..=20_000.0).contains(&parameter.cutoff_hz)
                || !(0.5..=4.0).contains(&parameter.resonance_q)
            {
                return Err(format!(
                    "Filter {} braucht 20 bis 20000 Hz und Q 0,5 bis 4",
                    effect.id.0
                ));
            }
        }
        EffectKind::Saturation => {
            let parameter: SaettigungsEffektParameter =
                serde_json::from_value(value).map_err(|_| {
                    format!(
                        "Saettigung {} hat unbekannte oder unvollstaendige Parameter",
                        effect.id.0
                    )
                })?;
            if !(0.0..=24.0).contains(&parameter.drive_db) {
                return Err(format!(
                    "Saettigung {} braucht 0 bis 24 dB Drive",
                    effect.id.0
                ));
            }
            if !matches!(parameter.fassung, None | Some(1 | 2)) {
                return Err(format!("Saettigung {}: Fassung ist 1 oder 2", effect.id.0));
            }
        }
        EffectKind::Compressor => {
            let parameter: KompressorEffektParameter =
                serde_json::from_value(value).map_err(|_| {
                    format!(
                        "Kompressor {} hat unbekannte oder unvollstaendige Parameter",
                        effect.id.0
                    )
                })?;
            if !(-60.0..=0.0).contains(&parameter.threshold_dbfs)
                || !(1.0..=20.0).contains(&parameter.ratio)
                || !(0.1..=200.0).contains(&parameter.attack_ms)
                || !(1.0..=2_000.0).contains(&parameter.release_ms)
                || !(0.0..=24.0).contains(&parameter.knee_db)
                || !(-24.0..=24.0).contains(&parameter.makeup_db)
            {
                return Err(format!(
                    "Kompressor {} hat Werte ausserhalb der festgelegten dB-, Ratio- oder Zeitbereiche",
                    effect.id.0
                ));
            }
        }
        EffectKind::DistortionChain => {
            let parameter: VerzerrerEffektParameter =
                serde_json::from_value(value).map_err(|_| {
                    format!(
                        "Verzerrer {} hat unbekannte oder unvollstaendige Parameter",
                        effect.id.0
                    )
                })?;
            for (name, wert) in parameter.werte() {
                let ausserhalb =
                    verzerrer_bereich(name).is_none_or(|(min, max)| !(min..=max).contains(&wert));
                if ausserhalb {
                    return Err(format!(
                        "Verzerrer {}: {name} liegt ausserhalb seines Bereichs",
                        effect.id.0
                    ));
                }
            }
        }
        EffectKind::Movement => {
            let parameter: BewegungsEffektParameter =
                serde_json::from_value(value).map_err(|_| {
                    format!(
                        "Bewegung {} hat unbekannte oder unvollstaendige Parameter",
                        effect.id.0
                    )
                })?;
            for (name, wert) in parameter.werte() {
                let ausserhalb =
                    bewegung_bereich(name).is_none_or(|(min, max)| !(min..=max).contains(&wert));
                let zu_kurz = name == "rateBeats" && wert > 0.0 && wert < BEWEGUNG_MIN_SCHLAEGE;
                if ausserhalb || zu_kurz {
                    return Err(format!(
                        "Bewegung {}: {name} liegt ausserhalb seines Bereichs",
                        effect.id.0
                    ));
                }
            }
            if !parameter.stufen_passen() {
                return Err(format!(
                    "Bewegung {}: stages ist beim Chorus 1 bis 3, beim Phaser 4, 6, 8, 10 oder 12",
                    effect.id.0
                ));
            }
        }
        EffectKind::Gate => {
            let parameter: TakttorEffektParameter =
                serde_json::from_value(value).map_err(|_| {
                    format!(
                        "Takttor {} hat unbekannte oder unvollstaendige Parameter",
                        effect.id.0
                    )
                })?;
            for (name, wert) in parameter.werte() {
                if tor_bereich(name).is_none_or(|(min, max)| !(min..=max).contains(&wert)) {
                    return Err(format!(
                        "Takttor {}: {name} liegt ausserhalb seines Bereichs",
                        effect.id.0
                    ));
                }
            }
            if parameter.steps.is_empty()
                || parameter.steps.len() > TOR_SCHRITTE_MAX
                || parameter
                    .steps
                    .iter()
                    .any(|s| !(0.0..=1.0).contains(&s.level) || !(0.05..=1.0).contains(&s.length))
            {
                return Err(format!(
                    "Takttor {} braucht 1 bis 32 Schritte, Höhe 0 bis 1 und Länge 0,05 bis 1",
                    effect.id.0
                ));
            }
        }
        kind => {
            let tafel = spurtafel(kind).ok_or("Diese Effektart hat keine Reglertafel")?;
            spureffekte::pruefe(effect, tafel)?;
        }
    }
    Ok(())
}

pub fn filter_parameter(effect: &Effect) -> Result<FilterEffektParameter, String> {
    typed_parameters(effect)
}

pub fn saettigung_parameter(effect: &Effect) -> Result<SaettigungsEffektParameter, String> {
    typed_parameters(effect)
}

pub fn kompressor_parameter(effect: &Effect) -> Result<KompressorEffektParameter, String> {
    typed_parameters(effect)
}

pub fn verzerrer_parameter(effect: &Effect) -> Result<VerzerrerEffektParameter, String> {
    typed_parameters(effect)
}

pub fn bewegung_parameter(effect: &Effect) -> Result<BewegungsEffektParameter, String> {
    typed_parameters(effect)
}

pub fn takttor_parameter(effect: &Effect) -> Result<TakttorEffektParameter, String> {
    typed_parameters(effect)
}

fn typed_parameters<T: for<'de> Deserialize<'de>>(effect: &Effect) -> Result<T, String> {
    let value = Value::Object(
        effect
            .parameters
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
    );
    serde_json::from_value(value)
        .map_err(|error| format!("Effekt {} hat ungueltige Parameter: {error}", effect.id.0))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn effekt(kind: EffectKind, parameters: Value) -> Effect {
        Effect {
            id: super::super::ObjectId("fx:parameter-test".into()),
            kind,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: parameters
                .as_object()
                .unwrap()
                .iter()
                .map(|(key, value)| (key.clone(), value.clone()))
                .collect(),
        }
    }

    fn bewegung(mode: &str, stages: u8, rate_beats: f64) -> Value {
        json!({"mode":mode,"stages":stages,"rateHz":0.5,"rateBeats":rate_beats,"depth":0.5,"width":1.0,"color":-1.0})
    }

    #[test]
    fn neue_effektparameter_sind_vollstaendig_geschlossen_und_typisiert() {
        for (kind, value) in [
            (
                EffectKind::Filter,
                json!({"mode":"bandpass","cutoffHz":900.0,"resonanceQ":2.0}),
            ),
            (EffectKind::Saturation, json!({"driveDb":12.0})),
            (EffectKind::Saturation, json!({"driveDb":12.0,"fassung":1})),
            (EffectKind::Saturation, json!({"driveDb":12.0,"fassung":2})),
            (
                EffectKind::Compressor,
                json!({
                    "thresholdDbfs":-20.0,"ratio":4.0,"attackMs":10.0,
                    "releaseMs":100.0,"kneeDb":6.0,"makeupDb":2.0
                }),
            ),
            (
                EffectKind::DistortionChain,
                json!({
                    "splitHz":20.0,"bodyDb":-60.0,"biteHz":900.0,"distortionDb":40.0,
                    "hardness":1.0,"asymmetry":0.0,"toneHz":16000.0,"tightness":1.0
                }),
            ),
            (EffectKind::Movement, bewegung("phaser", 12, 0.25)),
            (EffectKind::Movement, bewegung("chorus", 3, 0.0)),
            (EffectKind::Movement, bewegung("tremolo", 1, 64.0)),
        ] {
            pruefe_effekt_parameter(&effekt(kind, value)).unwrap();
        }

        for (kind, value) in [
            (
                EffectKind::Filter,
                json!({"mode":"sweep","cutoffHz":900.0,"resonanceQ":1.0}),
            ),
            (
                EffectKind::Filter,
                json!({"mode":"lowpass","cutoffHz":900.0,"resonanceQ":1.0,"future":1}),
            ),
            (EffectKind::Saturation, json!({"driveDb":24.1})),
            (EffectKind::Saturation, json!({"driveDb":12.0,"fassung":3})),
            (
                EffectKind::Compressor,
                json!({
                    "thresholdDbfs":-20.0,"ratio":4.0,"attackMs":10.0,
                    "releaseMs":100.0,"kneeDb":6.0
                }),
            ),
            // Verzerrer: ueber der Grenze, ein fremder Schluessel, ein fehlender.
            (
                EffectKind::DistortionChain,
                json!({
                    "splitHz":150.0,"bodyDb":0.0,"biteHz":500.0,"distortionDb":40.5,
                    "hardness":0.25,"asymmetry":0.15,"toneHz":6500.0,"tightness":0.5
                }),
            ),
            (
                EffectKind::DistortionChain,
                json!({
                    "splitHz":150.0,"bodyDb":0.0,"biteHz":500.0,"distortionDb":24.0,
                    "hardness":0.25,"asymmetry":0.15,"toneHz":6500.0,"tightness":0.5,"driveDb":6.0
                }),
            ),
            (
                EffectKind::DistortionChain,
                json!({
                    "splitHz":150.0,"bodyDb":0.0,"biteHz":500.0,"distortionDb":24.0,
                    "hardness":0.25,"asymmetry":0.15,"toneHz":6500.0
                }),
            ),
            // Bewegung: Stufen, die es bei der Art nicht gibt, ein zu kurzer Umlauf, eine fremde Art.
            (EffectKind::Movement, bewegung("chorus", 4, 0.0)),
            (EffectKind::Movement, bewegung("phaser", 7, 0.0)),
            (EffectKind::Movement, bewegung("flanger", 2, 0.1)),
            (EffectKind::Movement, bewegung("rotor", 2, 0.0)),
        ] {
            assert!(pruefe_effekt_parameter(&effekt(kind, value)).is_err());
        }
        // Und je Regler: ueber der Grenze, ein fehlender, ein fremder Schluessel.
        for &(name, _, max, _) in &BEWEGUNG_REGLER {
            let mut zu_viel = effekt(EffectKind::Movement, bewegung("ensemble", 2, 0.0));
            let mut fehlt = zu_viel.clone();
            zu_viel.parameters.insert(name.into(), json!(max * 1.01));
            assert!(pruefe_effekt_parameter(&zu_viel).is_err(), "{name}");
            fehlt.parameters.remove(name);
            assert!(pruefe_effekt_parameter(&fehlt).is_err(), "{name}");
        }
        let mut fremd = effekt(EffectKind::Movement, bewegung("ensemble", 2, 0.0));
        fremd.parameters.insert("feedback".into(), json!(0.5));
        assert!(pruefe_effekt_parameter(&fremd).is_err());

        for kind in [
            EffectKind::Filter,
            EffectKind::Saturation,
            EffectKind::Compressor,
            EffectKind::DistortionChain,
            EffectKind::Movement,
            EffectKind::Gate,
        ] {
            let mut standard = effekt(kind, json!({}));
            standard.parameters = default_effekt_parameter(kind);
            pruefe_effekt_parameter(&standard).unwrap();
        }
        // Jeder Regler des Verzerrers ist Klangparameter und Automationsziel nur dieser Art.
        for &(name, min, max, _) in &VERZERRER_REGLER {
            assert_eq!(klangparameter_bereich(name), Some((min, max)));
            assert_eq!(
                automationsbereich(EffectKind::DistortionChain, name),
                Some((min, max))
            );
            assert_eq!(automationsbereich(EffectKind::Compressor, name), None);
        }
        assert_eq!(
            automationsbereich(EffectKind::DistortionChain, "driveDb"),
            None
        );
        // Ebenso die Bewegung; nur die Periode in Schlaegen ist eine Wahl und keine Fahrt.
        for &(name, min, max, _) in &BEWEGUNG_REGLER {
            assert_eq!(klangparameter_bereich(name), Some((min, max)));
            assert_eq!(
                automationsbereich(EffectKind::Movement, name),
                (name != "rateBeats").then_some((min, max)),
                "{name}"
            );
            assert_eq!(automationsbereich(EffectKind::DistortionChain, name), None);
        }
    }

    /// Das Takttor: die Quelle wird je Folge in eine Stimme aufgelöst; Unsinn ist ein Satz.
    #[test]
    fn das_takttor_prueft_seine_schritte_und_loest_seine_quelle_auf() {
        let mut tor = effekt(EffectKind::Gate, json!({}));
        tor.parameters = default_effekt_parameter(EffectKind::Gate);
        assert_eq!(takttor_parameter(&tor).unwrap().steps.len(), 32);
        loese_torquelle(&mut tor, |_| Some(3));
        assert_eq!(takttor_parameter(&tor).unwrap().source_voice, None);
        tor.parameters
            .insert("sourceTrackId".into(), json!("spur:hat"));
        loese_torquelle(&mut tor, |id| (id == "spur:hat").then_some(3));
        assert_eq!(takttor_parameter(&tor).unwrap().source_voice, Some(3));
        pruefe_effekt_parameter(&tor).unwrap();
        loese_torquelle(&mut tor, |_| None);
        assert_eq!(takttor_parameter(&tor).unwrap().source_voice, None);
        for (name, wert) in [
            ("steps", json!([])),
            ("steps", json!([{"level":1.2,"length":0.5,"tie":false}])),
            ("stepCount", json!(33)),
            ("closeMs", json!(4.0)),
            ("rate", json!(1.0)),
        ] {
            let mut falsch = tor.clone();
            falsch.parameters.insert(name.into(), wert);
            assert!(pruefe_effekt_parameter(&falsch).is_err(), "{name}");
        }
    }

    #[test]
    fn alte_kompressoren_bleiben_lesbar_und_sidechain_ist_optional_geschlossen() {
        let mut effect = effekt(EffectKind::Compressor, json!({}));
        effect.parameters = default_effekt_parameter(effect.kind);
        assert_eq!(
            kompressor_parameter(&effect).unwrap().sidechain_track_id,
            None
        );
        effect
            .parameters
            .insert("sidechainTrackId".into(), json!("track:key"));
        pruefe_effekt_parameter(&effect).unwrap();
        assert_eq!(
            kompressor_parameter(&effect).unwrap().sidechain_track_id,
            Some(super::super::ObjectId("track:key".into()))
        );
        effect
            .parameters
            .insert("sidechainTrackId".into(), json!(null));
        assert!(
            kompressor_parameter(&effect)
                .unwrap()
                .sidechain_track_id
                .is_none()
        );
        effect
            .parameters
            .insert("sidechainTrackId".into(), json!(3));
        assert!(pruefe_effekt_parameter(&effect).is_err());
        effect
            .parameters
            .insert("sidechainTrackId".into(), json!("track:key"));
        effect
            .parameters
            .insert("sidechainFuture".into(), json!(true));
        assert!(pruefe_effekt_parameter(&effect).is_err());
    }
}
