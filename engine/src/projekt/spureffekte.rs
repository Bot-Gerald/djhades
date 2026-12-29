//! Wie bei jedem Insert steht das Ganze in `Effect.parameters`, vollständig und ohne fremde Schlüssel. Nur ein Regler,
//! der nach seiner Art dazukam, darf fehlen.

use super::spurtafeln::{
    self, Reglerart, Spurtafel, Spurwahl, TAKT_MIN_SCHLAEGE, VOKALE, VOKALSCHRITTE,
};
use super::{Effect, EffectKind, Parameters};
use serde_json::{Map, Value, json};
use std::borrow::Cow;

/// Die Tafel einer Art; `None` für die Arten mit eigenem Vertrag in `effekt_parameter.rs`.
pub fn spurtafel(kind: EffectKind) -> Option<&'static Spurtafel> {
    Some(match kind {
        EffectKind::ClubFilter => &spurtafeln::CLUBFILTER,
        EffectKind::TapeEcho => &spurtafeln::BANDECHO,
        EffectKind::Amplifier => &spurtafeln::VERSTAERKER,
        EffectKind::FrequencyShifter => &spurtafeln::FREQUENZSCHIEBER,
        EffectKind::GrainCloud => &spurtafeln::KOERNERWOLKE,
        EffectKind::Vowel => &spurtafeln::SPRECHEN,
        EffectKind::Resonator => &spurtafeln::KLANGKOERPER,
        EffectKind::Density => &spurtafeln::DICHTE,
        _ => return None,
    })
}

/// Die Vorgaben einer Art als Projektparameter.
pub fn vorgaben(tafel: &Spurtafel) -> Map<String, Value> {
    tafel
        .regler
        .iter()
        .map(|r| (r.name.to_string(), json!(r.vorgabe)))
        .chain(
            tafel
                .wahlen
                .iter()
                .filter_map(|w| Some((w.name.to_string(), json!(w.werte.first()?)))),
        )
        .collect()
}

/// Der Bereich eines Reglers, gleich welcher Art er gehört.
pub fn bereich(name: &str) -> Option<(f64, f64)> {
    spurtafeln::regler_nach_name(name).map(|r| (r.min, r.max))
}

/// Prüft die Parameter eines Spureffekts: nur die Schlüssel der Tafel, jede Zahl im Bereich, jede Wahl bekannt. Fehlen
/// darf nur, was später dazukam.
pub fn pruefe(effect: &Effect, tafel: &'static Spurtafel) -> Result<(), String> {
    let (wort, id, p) = (tafel.wort, &effect.id.0, &effect.parameters);
    let vollstaendig = p
        .keys()
        .all(|k| tafel.regler(k).is_some() || tafel.wahlen.iter().any(|w| w.name == k))
        && tafel
            .regler
            .iter()
            .all(|r| p.get(r.name).map_or(r.spaeter, Value::is_number))
        && tafel
            .wahlen
            .iter()
            .all(|w| p.get(w.name).is_some_and(Value::is_string));
    if !vollstaendig {
        return Err(format!(
            "{wort} {id} hat unbekannte oder unvollstaendige Parameter"
        ));
    }
    for r in tafel.regler {
        let wert = zahl(p, tafel, r.name);
        let zu_kurz = r.art == Reglerart::Takt && wert > 0.0 && wert < TAKT_MIN_SCHLAEGE;
        if !(r.min..=r.max).contains(&wert) || zu_kurz {
            return Err(format!(
                "{wort} {id}: {} liegt ausserhalb seines Bereichs",
                r.name
            ));
        }
    }
    for w in tafel.wahlen {
        if !p
            .get(w.name)
            .and_then(Value::as_str)
            .is_some_and(|v| w.kennt(v))
        {
            let erlaubt = if w.folge() {
                format!("{VOKALSCHRITTE} Buchstaben aus {VOKALE}")
            } else {
                w.werte.join(" oder ")
            };
            return Err(format!("{wort} {id}: {} ist {erlaubt}", w.name));
        }
    }
    Ok(())
}

fn zahl(p: &Parameters, tafel: &Spurtafel, name: &str) -> f64 {
    p.get(name)
        .and_then(Value::as_f64)
        .or_else(|| spaetere_vorgabe(tafel, name))
        .unwrap_or(f64::NAN)
}

/// Was ein Regler gilt, der später dazukam und in diesem Projekt fehlt.
fn spaetere_vorgabe(tafel: &Spurtafel, name: &str) -> Option<f64> {
    tafel.regler(name).filter(|r| r.spaeter).map(|r| r.vorgabe)
}

/// Dasselbe für einen Effekt; `None`, wenn es den Regler nicht gibt oder er dastehen muss.
pub fn vorgabe_wenn_er_fehlt(kind: EffectKind, name: &str) -> Option<f64> {
    spaetere_vorgabe(spurtafel(kind)?, name)
}

/// Die Parameter samt allem, was später dazukam. So sind ein altes Projekt und derselbe Effekt nach dem ersten Dreh an
/// einem neuen Regler dasselbe Gerät mit anderem Wert.
pub fn ergaenzt(effect: &Effect) -> Cow<'_, Parameters> {
    let mut alle = Cow::Borrowed(&effect.parameters);
    for r in spurtafel(effect.kind).into_iter().flat_map(|t| t.regler) {
        if r.spaeter && !effect.parameters.contains_key(r.name) {
            alle.to_mut().insert(r.name.into(), json!(r.vorgabe));
        }
    }
    alle
}

fn platz(p: &Parameters, wahl: &Spurwahl) -> Option<usize> {
    let wert = p.get(wahl.name)?.as_str()?;
    wahl.werte.iter().position(|w| *w == wert)
}

/// Die geprüften Werte eines Effekts für den Bau seines Klangs.
#[derive(Debug, Clone, Copy)]
pub struct Spurwerte<'a> {
    effect: &'a Effect,
    tafel: &'static Spurtafel,
}

impl<'a> Spurwerte<'a> {
    pub fn neu(effect: &'a Effect) -> Result<Self, String> {
        let tafel = spurtafel(effect.kind).ok_or("Diese Effektart hat keine Reglertafel")?;
        pruefe(effect, tafel)?;
        Ok(Self { effect, tafel })
    }

    /// Als `f32` gerundet, wie ein Live-Wert ankommt: Beide Wege führen zum selben Klang.
    pub fn zahl(&self, name: &str) -> f32 {
        zahl(&self.effect.parameters, self.tafel, name) as f32
    }

    /// Der Platz der Wahl in ihrer Liste.
    pub fn wahl(&self, name: &str) -> usize {
        self.tafel
            .wahlen
            .iter()
            .find(|w| w.name == name)
            .and_then(|w| platz(&self.effect.parameters, w))
            .unwrap_or(0)
    }

    /// Eine Folge im Wortlaut.
    pub fn folge(&self, name: &str) -> &str {
        let wert = self.effect.parameters.get(name);
        wert.and_then(Value::as_str).unwrap_or("")
    }

    pub fn mix(&self) -> f32 {
        self.effect.mix as f32
    }
}

/// Jede Tafel mit ihrer Art, für Tests, die über alle Spureffekte laufen.
#[cfg(test)]
pub(crate) fn tafelarten() -> impl Iterator<Item = (&'static Spurtafel, EffectKind)> {
    spurtafeln::TAFELN.iter().map(|&t| {
        let kind =
            serde_json::from_value(json!(t.art)).expect("die Tafel nennt den Namen im Projekt");
        (t, kind)
    })
}

#[cfg(test)]
pub(crate) fn effekt_fuer_test(
    kind: EffectKind,
    mix: f64,
    zahlen: &[(&str, f64)],
    wahlen: &[(&str, &str)],
) -> Effect {
    let mut parameters = super::effekt_parameter::default_effekt_parameter(kind);
    for (name, wert) in zahlen {
        assert!(parameters.insert((*name).into(), json!(wert)).is_some());
    }
    for (name, wert) in wahlen {
        assert!(parameters.insert((*name).into(), json!(wert)).is_some());
    }
    Effect {
        id: super::ObjectId("fx:spureffekt".into()),
        kind,
        enabled: true,
        bypassed: false,
        mix,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters,
    }
}

#[cfg(test)]
mod tests {
    use super::super::effekt_parameter::{
        automationsbereich, klangparameter_bereich, pruefe_effekt_parameter,
    };
    use super::*;

    #[test]
    fn tafeln_sind_vollstaendig_geprueft_und_eindeutig() {
        for (tafel, kind) in tafelarten() {
            assert_eq!(spurtafel(kind).unwrap().art, tafel.art);
            assert!(kind.ist_vollsignal_insert());
            assert_eq!(kind.vorgabe_mix(), tafel.mix);
            let gut = effekt_fuer_test(kind, 1.0, &[], &[]);
            pruefe_effekt_parameter(&gut).unwrap();
            for r in tafel.regler {
                assert_eq!(
                    klangparameter_bereich(r.name),
                    Some((r.min, r.max)),
                    "{}",
                    r.name
                );
                let gefahren = automationsbereich(kind, r.name);
                assert_eq!(gefahren.is_some(), r.art.faehrt(), "{}", r.name);
                assert!((r.min..=r.agent_max).contains(&r.vorgabe) && r.agent_max <= r.max);
                assert!(
                    crate::audio::effekt_live_kennung(r.name)
                        .is_some_and(|k| { crate::audio::effektfolge::effekt_live_passt(kind, k) }),
                    "{} braucht eine Live-Kennung",
                    r.name
                );
                for falsch in [r.min - 0.01, r.max + 0.01, f64::NAN] {
                    let e = effekt_fuer_test(kind, 1.0, &[(r.name, falsch)], &[]);
                    assert!(pruefe_effekt_parameter(&e).is_err(), "{} {falsch}", r.name);
                }
                let mut fehlt = gut.clone();
                fehlt.parameters.remove(r.name);
                assert_eq!(
                    pruefe_effekt_parameter(&fehlt).is_ok(),
                    r.spaeter,
                    "{}",
                    r.name
                );
                if r.spaeter {
                    let wert = Spurwerte::neu(&fehlt).unwrap().zahl(r.name);
                    assert_eq!(wert, r.vorgabe as f32, "{}", r.name);
                    assert_eq!(*ergaenzt(&fehlt), gut.parameters);
                }
            }
            for w in tafel.wahlen {
                for wert in w.werte {
                    let e = effekt_fuer_test(kind, 1.0, &[], &[(w.name, wert)]);
                    pruefe_effekt_parameter(&e).unwrap();
                }
                let e = effekt_fuer_test(kind, 1.0, &[], &[(w.name, "unbekannt")]);
                assert!(pruefe_effekt_parameter(&e).is_err());
            }
            let mut fremd = gut.clone();
            fremd.parameters.insert("fremd".into(), json!(1.0));
            assert!(pruefe_effekt_parameter(&fremd).is_err());
        }
        // Eine Folge nimmt jede Mischung ihrer Buchstaben, aber genau sechzehn.
        for (folge, gut) in [
            ("aeiouoieaaeeiiou", true),
            ("aeiouoieaaeeiio", false),
            ("aeiouoieaaeeiioua", false),
            ("aeiouoieaaeeiioy", false),
            ("AEIOUOIEAAEEIIOU", false),
            ("aeiouoieaaeeiiä", false),
        ] {
            let e = effekt_fuer_test(EffectKind::Vowel, 1.0, &[], &[("vowels", folge)]);
            assert_eq!(pruefe_effekt_parameter(&e).is_ok(), gut, "{folge}");
            assert_eq!(
                Spurwerte::neu(&e).is_ok_and(|w| w.folge("vowels") == folge),
                gut
            );
        }
        let kurz = effekt_fuer_test(EffectKind::TapeEcho, 1.0, &[("timeBeats", 0.03)], &[]);
        assert!(pruefe_effekt_parameter(&kurz).is_err());
        assert!(automationsbereich(EffectKind::Echo, "feedback").is_none());
        assert!(automationsbereich(EffectKind::Saturation, "driveDb").is_some());
    }
}
