//! Die eine Namensbindung der Automation für Live und Offline.
//!
//! Ein Name, den niemand kennt, ist kein Abbruch, sondern ein Hinweis: Die Bahn bleibt wirkungslos, live wie
//! offline. Die Kanalziele der Decks bindet der Live-Weg selbst.
//!
//! Läuft nur auf dem Steuerpfad (Aktivieren einer Zeitlinie, Vorbereiten eines
//! Renders), nie im Callback.

use super::compiler::IdRegistry;
use super::{ObjectHandle, ParameterHandle};
use crate::audio::AutomationsZiel;
use crate::audio::geraete::{self as katalog, GeraeteStimme};
use crate::projekt::{AutomationLane, Track, TrackContent};

/// Ob ein Automationsname ein Geräteregler ist: die Kennungen der Tafeln tragen
/// einen Punkt, die alten Reglernamen nie (`katalog::ParamDef::kennung`).
pub(crate) fn ist_geraeteregler(parameter: &str) -> bool {
    parameter.contains('.')
}

/// Die Namen einer Pegelbahn: die, die [`binde_automation`] an den Pegel einer Stimme bindet.
pub(crate) const PEGELBAHNEN: [&str; 3] = ["linearGain", "linear_gain", "gain"];

/// Ergebnis der Bindung: die Routen für `EreignisRouting::binde_parameter_an`
/// und die Hinweise für Bahnen, die nichts bewegen.
#[derive(Debug, Default)]
pub(crate) struct Bindungen {
    pub routen: Vec<(ParameterHandle, ObjectHandle, AutomationsZiel)>,
    pub hinweise: Vec<String>,
}

impl Bindungen {
    /// Trägt die Routen in ein Routing ein, höchstens so viele, wie dort frei
    /// sind. Gibt das Routing und die Zahl der ausgelassenen Routen zurück: Der
    /// Rest wird ein Hinweis statt einer Absage der Zeitlinie. Eine schon
    /// vorhandene gleiche Bindung (derselbe Name am selben Ziel) bleibt stehen.
    pub(crate) fn eintragen(
        &self,
        mut routing: crate::audio::EreignisRouting,
    ) -> (crate::audio::EreignisRouting, usize) {
        let mut ausgelassen = 0;
        for &(parameter, objekt, ziel) in &self.routen {
            if routing.freie_parameterplaetze() == 0 {
                ausgelassen += 1;
                continue;
            }
            // Ein Fehler heisst hier nur „dieselbe Bindung steht schon“: Sie gilt.
            if let Ok(neu) = routing.binde_parameter_an(parameter, objekt, ziel) {
                routing = neu;
            }
        }
        (routing, ausgelassen)
    }
}

/// Das Ziel eines Gerätereglers auf einer Spur, oder `None`, wenn die Spur keine
/// Gerätestimme trägt oder deren Tafel den Namen nicht kennt.
pub(crate) fn geraeteziel(track: &Track, parameter: &str) -> Option<AutomationsZiel> {
    let stimme = geraetestimme(track)?;
    let index = katalog::param_index(stimme, parameter)?;
    let p = katalog::tafel(stimme).get(usize::from(index))?;
    Some(AutomationsZiel::GeraetParam {
        index,
        log: p.kurve == katalog::Kurve::Log,
        stufen: p.stufen.is_some(),
    })
}

/// Das Ziel eines Effektreglers auf einer Sequenzerspur, oder `None`, wenn die Spur den Effekt nicht trägt oder seine
/// Art den Regler nicht kennt.
fn effektziel(
    track: &Track,
    effekt: &crate::projekt::ObjectId,
    parameter: &str,
) -> Option<AutomationsZiel> {
    use crate::audio::effektfolge::{
        effekt_in_oktaven, effekt_kurz, effekt_live_kennung, effekt_live_passt,
    };
    let e = track.channel.effects.iter().find(|e| &e.id == effekt)?;
    let kennung = effekt_live_kennung(parameter)?;
    if !effekt_live_passt(e.kind, kennung) {
        return None;
    }
    let send = parameter == "mix" && !e.kind.ist_vollsignal_insert();
    Some(AutomationsZiel::EffektParam {
        effekt: effekt_kurz(&e.id.0),
        kennung,
        log: effekt_in_oktaven(parameter),
        faktor: if send {
            track.channel.effekt_send_faktor() as f32
        } else {
            1.0
        },
    })
}

/// Der Name einer Bahn im Plan. Zwei Effekte derselben Spur tragen denselben Reglernamen, darum gehört die Kennung des
/// Effekts dazu.
pub(super) fn bahnname(lane: &AutomationLane) -> String {
    match &lane.effect_id {
        Some(id) => format!("fx:{}:{}", id.0, lane.parameter),
        None => lane.parameter.clone(),
    }
}

/// Der erlaubte Wertebereich eines Gerätereglers auf einer Spur: `min..=max` der
/// Tafel, bei Stufenreglern `0..=Stufen−1`. `None`, wenn die Spur den Regler nicht
/// kennt — dann bleibt die Bahn gültig und stumm.
pub(crate) fn geraetebereich(track: &Track, parameter: &str) -> Option<(f64, f64)> {
    let stimme = geraetestimme(track)?;
    let index = katalog::param_index(stimme, parameter)?;
    let p = katalog::tafel(stimme).get(usize::from(index))?;
    Some(match p.stufen {
        Some(stufen) => (0.0, stufen.len().saturating_sub(1) as f64),
        None => (p.min, p.max),
    })
}

pub(crate) const FAHRT_PUNKTE_MAX: usize = 2048;
/// Höchstens so viele eingeschaltete Gerätebahnen trägt ein Muster: so viele
/// Plätze hat die Fahrtenbank (`audio/sequenzer/fahrten.rs`).
pub(crate) const FAHRT_BAHNEN_JE_MUSTER_MAX: usize = 32;

/// Die Gerätestimme einer Instrumentspur, aus dem Namen ihres Klangs.
pub(crate) fn geraetestimme(track: &Track) -> Option<GeraeteStimme> {
    let TrackContent::Instrument { instrument } = &track.content else {
        return None;
    };
    match crate::audio::Klangart::von_name(&instrument.name)? {
        crate::audio::Klangart::Geraet(g) => Some(g),
        _ => None,
    }
}

/// Bindet die eingeschalteten Bahnen an ihre Ziele.
///
/// `spuren` sind die Spuren, deren Kanal und Gerät gelten (für die Güte des
/// Kanalfilters und die Tafel); eine Bahn auf ein anderes Ziel bindet nur mit
/// einem alten Namen. Jedes Paar (Name, Ziel) einmal.
pub(crate) fn binde_automation<'a>(
    registry: &IdRegistry,
    spuren: &[&Track],
    bahnen: impl IntoIterator<Item = &'a AutomationLane>,
) -> Bindungen {
    let mut ergebnis = Bindungen::default();
    for lane in bahnen {
        if !lane.enabled {
            continue;
        }
        let spur = spuren.iter().find(|t| t.id == lane.target_id).copied();
        // Ein Effekt einer Schnittspur gehört dem Gruppenbus, nicht dem Sequenzer.
        if lane.effect_id.is_some()
            && !spur.is_some_and(|t| matches!(t.content, TrackContent::Instrument { .. }))
        {
            continue;
        }
        let ziel = match lane.parameter.as_str() {
            name if lane.effect_id.is_some() => {
                spur.and_then(|t| effektziel(t, lane.effect_id.as_ref()?, name))
            }
            name if PEGELBAHNEN.contains(&name) => Some(AutomationsZiel::StimmeGain),
            "bassFilter" => Some(AutomationsZiel::StimmeFilter {
                guete: crate::audio::dsp::Q_NEUTRAL,
            }),
            "filter" | "filterPosition" | "filter_position" => {
                Some(AutomationsZiel::StimmeFilter {
                    guete: spur.map_or(crate::audio::dsp::Q_NEUTRAL, |t| {
                        t.channel.filter.resonance as f32
                    }),
                })
            }
            name if spur.is_none() && crate::audio::clubfahrt_platz(name).is_some() => {
                crate::audio::clubfahrt_platz(name)
                    .map(|platz| AutomationsZiel::Clubfilter { platz })
            }
            name if ist_geraeteregler(name) => spur.and_then(|t| geraeteziel(t, name)),
            _ => None,
        };
        let Some(ziel) = ziel else {
            // Bahnen auf fremde Ziele (`fader` eines Decks, Spuren eines anderen Sequenzers) gehören nicht
            // hierher und bleiben ohne Satz.
            if spur.is_some() {
                ergebnis.hinweise.push(format!(
                    "Die Automationsbahn {} ({}) bewegt nichts: Das Ziel kennt diesen Regler nicht.",
                    lane.id.0, lane.parameter
                ));
            }
            continue;
        };
        let (Ok(parameter), Ok(objekt)) = (
            registry.parameter_handle(&bahnname(lane)),
            registry.handle(&lane.target_id),
        ) else {
            continue;
        };
        if ergebnis
            .routen
            .iter()
            .any(|&(p, o, _)| p == parameter && o == objekt)
        {
            continue;
        }
        ergebnis.routen.push((parameter, objekt, ziel));
    }
    ergebnis
}
