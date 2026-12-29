use crate::projekt::{ChannelSettings, ObjectId};
use crate::ressourcen::renderherkunft::Renderfassung;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct AufbauZiel {
    pub effekt_id: ObjectId,
    pub parameter: String,
    pub von: f64,
    pub bis: f64,
    pub kurve: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Aufbau {
    pub wert: f64,
    pub ziele: Vec<AufbauZiel>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Optionen {
    /// original, hall, echo oder hallEcho; Inserts bleiben bei Raum/Echo in ihrer Reihenfolge.
    pub art: String,
    pub rueckwaerts: bool,
    pub nur_nass: bool,
    pub fahne_s: f64,
    pub einblend_frames: u64,
    pub ausblend_frames: u64,
    /// einsatz: Beginn am Original; davor: Ende am Originalbeginn.
    pub position: String,
    pub aufbau: Option<Aufbau>,
}
impl Default for Optionen {
    fn default() -> Self {
        Self {
            art: "original".into(),
            rueckwaerts: true,
            nur_nass: false,
            fahne_s: 0.0,
            einblend_frames: 0,
            ausblend_frames: 0,
            position: "einsatz".into(),
            aufbau: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Plan {
    pub v: u8,
    pub projekt: String,
    pub revision: String,
    pub edit_revision: u64,
    pub original_clip: ObjectId,
    pub original_name: String,
    pub quellname: String,
    pub quelle: ObjectId,
    pub fassung: Renderfassung,
    pub von_frame: u64,
    pub bis_frame: u64,
    pub rate: u32,
    pub kanaele: u16,
    pub kanal: ChannelSettings,
    pub clip_gain: f32,
    pub bpm: f64,
    pub optionen: Optionen,
    pub start_s: f64,
    pub frames: u64,
}

pub(super) fn aufbau_anwenden(kanal: &mut ChannelSettings, aufbau: &Aufbau) -> Result<(), String> {
    if !aufbau.wert.is_finite()
        || !(0.0..=1.0).contains(&aufbau.wert)
        || aufbau.ziele.is_empty()
        || aufbau.ziele.len() > 32
    {
        return Err("Aufbau braucht einen Wert von 0 bis 1 und 1 bis 32 Ziele".into());
    }
    let mut gesehen = std::collections::HashSet::new();
    for ziel in &aufbau.ziele {
        if !gesehen.insert((&ziel.effekt_id, &ziel.parameter)) {
            return Err("Ein Aufbauziel ist doppelt gebunden".into());
        }
        let e = kanal
            .effects
            .iter_mut()
            .find(|e| e.id == ziel.effekt_id && e.enabled && !e.bypassed)
            .ok_or("Aufbauziel findet keinen aktiven Effekt")?;
        let u = match ziel.kurve.as_str() {
            "linear" => aufbau.wert,
            "weich" => aufbau.wert * aufbau.wert * (3.0 - 2.0 * aufbau.wert),
            _ => return Err("Aufbaukurve muss linear oder weich sein".into()),
        };
        let (min, max) = match ziel.parameter.as_str() {
            "mix" => (0.0, 1.0),
            "damping" | "length"
                if matches!(
                    e.kind,
                    crate::projekt::EffectKind::Hall | crate::projekt::EffectKind::Echo
                ) =>
            {
                (0.0, 1.0)
            }
            "beats" if e.kind == crate::projekt::EffectKind::Echo => (0.125, 4.0),
            _ => {
                return Err(
                    "Aufbauziel braucht mix, Hall/Echo length/damping oder Echo beats".into(),
                );
            }
        };
        if !ziel.von.is_finite()
            || !ziel.bis.is_finite()
            || !(min..=max).contains(&ziel.von)
            || !(min..=max).contains(&ziel.bis)
        {
            return Err("Aufbaugrenzen liegen ausserhalb der Zieleinheit".into());
        }
        let wert = ziel.von + (ziel.bis - ziel.von) * u;
        match ziel.parameter.as_str() {
            "mix" => e.mix = wert,
            "damping" => e.damping = wert,
            "length" => e.length = wert,
            "beats" => e.beats = wert,
            _ => return Err("Unbekanntes Aufbauziel".into()),
        }
    }
    Ok(())
}
