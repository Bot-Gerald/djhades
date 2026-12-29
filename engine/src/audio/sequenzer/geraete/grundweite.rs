//! Wie weit eine neue Spur offen steht: je Rolle eine Weite zwischen 0 und 1.
//!
//! Dieselbe Tafel gilt beim Anlegen eines Geräts (`projekt/geraete.rs`) und für den einen Griff im Mixer: Der Katalog
//! gibt sie der Oberfläche mit (`rollen[].weite`).
//!
//! Kick, Grollen und Bass bleiben in der Mitte, die Snare fast; je heller und kürzer eine Trommel klingt, desto weiter
//! steht sie. Ein Gerät mit eigenem Stereobild bekommt nichts dazu.

use super::katalog::{GeraeteStimme, PresetDef, RolleDef};

/// Die Presets von Lethe, die eine Melodie spielen und keinen Bass, neben allen, deren Kennung auf `-lead` endet.
const LETHE_MELODIE: [&str; 5] = [
    "lethe-zupf",
    "lethe-zap",
    "lethe-schwebung",
    "lethe-arp",
    "lethe-heuler",
];

/// Die Weite einer Trommelrolle; 0 für alles, was in der Mitte steht oder seine Seiten mitbringt.
pub fn grundweite(rolle: &RolleDef) -> f64 {
    match rolle.stimme {
        GeraeteStimme::DrumSnare | GeraeteStimme::VcoSnare => 0.2,
        GeraeteStimme::DrumTom
        | GeraeteStimme::VcoTom
        | GeraeteStimme::DrumRim
        | GeraeteStimme::ThreeRim
        | GeraeteStimme::DrumBell => 0.35,
        GeraeteStimme::DrumHat | GeraeteStimme::TableHat if rolle.rolle == "hatClosed" => 0.4,
        GeraeteStimme::DrumHat
        | GeraeteStimme::TableHat
        | GeraeteStimme::DrumClap
        | GeraeteStimme::RoomClap => 0.55,
        GeraeteStimme::DrumCymbal | GeraeteStimme::TableCymbal => 0.65,
        _ => 0.0,
    }
}

/// Eine Melodie steht enger als eine offene Hat: Ein einzelner Ton hat wenige Teiltöne, und je weiter er steht, desto mehr wandert er
/// mit seiner Höhe. An einer Säurelinie neigt sich hier jedes zwanzigste Sechzehntel um mehr als 3 dB.
const MELODIE: f64 = 0.5;

/// Die Weite einer neuen Spur mit diesem Preset: die der Rolle, bei Lethe entscheidet das Preset.
pub fn weite_neuer_spur(rolle: &RolleDef, preset: &PresetDef) -> f64 {
    let melodie = preset.kennung.ends_with("-lead") || LETHE_MELODIE.contains(&preset.kennung);
    if rolle.stimme == GeraeteStimme::MonoOta && melodie {
        return MELODIE;
    }
    grundweite(rolle)
}

#[cfg(test)]
mod tests {
    use super::super::katalog::GeraeteArt;
    use super::*;

    /// Jede Rolle jedes Geräts: Was in der Mitte stehen muss, steht dort; was offen steht, ist ein Klang mit gleichen
    /// Seiten und bleibt unter der vollen Weite. Kontrolle: Die offene Hat steht weiter als die geschlossene.
    #[test]
    fn kick_und_bass_bleiben_in_der_mitte_und_nur_monoklaenge_gehen_auf() {
        let mut offen = 0;
        for art in GeraeteArt::ALLE {
            for rolle in art.def().rollen {
                let w = grundweite(rolle);
                assert!((0.0..=0.65).contains(&w), "{}: {w}", rolle.rolle);
                if rolle.stimme.ist_stereo() || rolle.stimme.hat_tonhoehe() {
                    assert_eq!(
                        w, 0.0,
                        "{} bringt seine Seiten mit oder ist Bass",
                        rolle.rolle
                    );
                }
                if ["kick", "rumble", "bass"].contains(&rolle.rolle) {
                    assert_eq!(w, 0.0, "{} steht in der Mitte", rolle.rolle);
                }
                offen += usize::from(w > 0.0);
            }
        }
        assert!(offen >= 20, "nur {offen} Rollen offen");
        for art in [GeraeteArt::AnalogDrums, GeraeteArt::ClubDrums] {
            let von = |name: &str| grundweite(art.def().rolle(name).expect("Rolle"));
            assert!(von("hatOpen") > von("hatClosed") && von("hatClosed") > von("snare"));
        }
    }

    /// Lethe ist Bass oder Melodie, je nach Preset. Kontrolle: Ihr erstes Preset ist ein Bass und bleibt zu.
    #[test]
    fn lethe_geht_nur_als_melodie_auf() {
        let def = GeraeteArt::MonoSynth.def();
        let von = |kennung: &str| {
            let preset = def.presets.iter().find(|p| p.kennung == kennung);
            weite_neuer_spur(&def.rollen[0], preset.expect("Preset"))
        };
        assert_eq!(von(def.presets[0].kennung), 0.0);
        for kennung in ["lethe-lead", "lethe-sturm-lead"]
            .iter()
            .chain(&LETHE_MELODIE)
        {
            assert_eq!(von(kennung), MELODIE, "{kennung}");
        }
    }
}
