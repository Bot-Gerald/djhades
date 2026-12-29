//! Instrumentspezifisches Parameterwissen. Ausschließlich Steuerpfad: JSON und
//! Texte gelangen nie in den Audiobefehl.

use serde_json::{Value, json};

use crate::audio::{KlangParam, Klangart};

/// Beschreibt nur Regler, die die Klangart tatsächlich annimmt.
pub fn parameters(kind: Klangart) -> Vec<Value> {
    kind.regler().iter().copied().map(|param| {
        let mut description = parameter(param);
        if param == KlangParam::Dauer {
            description["wirkung"] = json!(if kind == Klangart::Bass {
                "Faktor auf die feste Bass-Releasezeit 0,08 s; verändert weder Attack noch Gate-Länge."
            } else { "Faktor auf die T60-Abklingzeit der Percussion; verändert nicht die Gate-Länge." });
        }
        description
    }).collect()
}

fn parameter(param: KlangParam) -> Value {
    use KlangParam::*;
    let (name, unit, effect) = match param {
        Tiefe => (
            "Nachklingzeit",
            "s",
            "T60 der Sub-Amplitude; nach dieser Zeit um 60 dB abgefallen. Kein Gate-Sustain.",
        ),
        Oktave => (
            "Oktavanteil",
            "Anteil",
            "Mischt den Sinus eine Oktave über dem Grundton hinzu; die Summe wird ausgeglichen.",
        ),
        Hoehe => (
            "Filterhüllkurve",
            "Faktor",
            "Höhe der Acid-Filterhüllkurve; öffnet den Tiefpass über seiner Grundlage.",
        ),
        Abfall => (
            "Filterabfall",
            "s",
            "T60 der Filterhüllkurve, nicht der Lautstärke und nicht die Notenlänge.",
        ),
        Guete => (
            "Filtergüte",
            "Q",
            "Resonanz des Acid-Tiefpasses; höhere Güte betont die Filtergrenze.",
        ),
        Verhaeltnis => (
            "FM-Verhältnis",
            "m/c",
            "Frequenz des Modulators geteilt durch die Trägerfrequenz; verändert die Lage der Seitenbänder. 0,5 bedeutet Träger : Modulator = 2:1, 2 bedeutet 1:2.",
        ),
        Anschlag => (
            "FM-Anschlag",
            "Index",
            "Startindex der Frequenzmodulation; fällt auf 0,8 zurück und verändert die Obertöne.",
        ),
        Abklingen => (
            "FM-Abklingen",
            "s",
            "T60 des FM-Index, nicht der Amplitude. Bei FM-Anschlag 0,8 ist der Index konstant und dieser Regler ohne Wirkung.",
        ),
        Stimmen => (
            "Oszillatoren",
            "Anzahl",
            "3, 5 oder 7 Sägezähne pro Note, keine Polyphonie. Bei Spreizung 0 sind nur die Mitte und damit keine zusätzlichen Oszillatoren hörbar.",
        ),
        Spreizung => (
            "Spreizung",
            "Anteil",
            "Verstimmt und mischt die äußeren Sägezähne; bei 1 liegt die äußere Frequenz bis zu 4 % neben der Mitte.",
        ),
        Ausklang => (
            "Ausklang",
            "s",
            "Release nach Gate-Ende/Loslassen; verändert weder Attack noch Sustain.",
        ),
        Daempfung => (
            "Saitenausklang",
            "s",
            "T60-Ziel der gezupften Saite; beeinflusst die Rückkopplung ihrer Verzögerungsleitung.",
        ),
        Haerte => (
            "Anschlagshärte",
            "Anteil",
            "Färbt das Anregungsrauschen der Saite von weich bis hell; wirkt beim nächsten Anschlag.",
        ),
        Ton => (
            "Ton-/Filterlage",
            "HT",
            "Verschiebt Trommelton beziehungsweise Rauschfilter um Halbtöne; folgt keiner MIDI-Note.",
        ),
        Dauer => (
            "Länge",
            "×",
            "T60-Faktor der Percussion; beim Bass Faktor auf die feste Releasezeit 0,08 s. Keine Verlängerung des Gates.",
        ),
        Druck => (
            "Druck",
            "Anteil",
            "Weiche Verdichtung und zusätzliche Obertöne; 0 umgeht die Kennlinie.",
        ),
    };
    // Grenzen stammen direkt aus derselben Kanonisierung wie Spiegel und DSP.
    let mut description = json!({
        "param": param.name(), "platz": param.index(), "name": name,
        "einheit": unit, "min": param.kanonisch(f32::MIN),
        "max": param.kanonisch(f32::MAX), "normalwert": param.vorgabe(),
        "wirkung": effect,
    });
    match param {
        Verhaeltnis => {
            description["min"] = json!(0.5);
            description["max"] = json!(3.0);
            description["stufen"] = json!([
                {"wert":0.5,"name":"0,5"}, {"wert":2.0_f32/3.0,"name":"0,667"},
                {"wert":1,"name":"1"}, {"wert":2,"name":"2"}, {"wert":3,"name":"3"}
            ]);
        }
        Stimmen => {
            description["min"] = json!(3.0);
            description["max"] = json!(7.0);
            description["stufen"] = json!([
                {"wert":3,"name":"3"}, {"wert":5,"name":"5"}, {"wert":7,"name":"7"}
            ]);
            description["wirksamWenn"] = json!({"platz":KlangParam::Spreizung.index(),"ungleich":0,
                "grund":"Bei Spreizung 0 sind die äußeren Oszillatoren nicht hörbar."});
        }
        Abklingen => {
            description["wirksamWenn"] = json!({"platz":KlangParam::Anschlag.index(),"ungleich":0.8,
            "grund":"Bei FM-Anschlag 0,8 fällt der Index nicht ab."})
        }
        _ => {}
    }
    description
}

/// Der Normalwert ist der Grundklang, kein Preset und kein geschätzter Live-Wert.
pub fn catalog() -> Vec<Value> {
    Klangart::ALLE.into_iter().map(|kind| {
        use Klangart::*;
        let envelope = match kind {
            Bass => "ADSR: Attack 5 ms, Decay 120 ms, Sustain 0,4; Release 80 ms × Länge. Gate/Loslassen startet Release.",
            Acid => "Amplitude mit ADSR und Gate; zusätzliche fallende Filterhüllkurve. Filterabfall ist keine Notenlänge.",
            Pad => "ADSR: fester Attack 0,6 s, Sustain 1; Gate/Loslassen startet den einstellbaren Ausklang.",
            Lead => "ADSR: fester Attack 5 ms, Sustain 1; Gate/Loslassen startet den einstellbaren Ausklang.",
            Sub => "Exponentieller T60-Ausklang über Nachklingzeit. Notenlänge/Loslassen hält oder kürzt die Hüllkurve nicht.",
            EPiano => "Amplitude mit festem T60 1,2 s; FM-Index fällt separat. Notenlänge/Loslassen hält oder kürzt den Ton nicht.",
            Pluck => "Gezupfte Saite, eigener Ausklang über Saitenausklang. Kein Gate-Sustain, kein Abschneiden durch Loslassen.",
            Stumm => "Kein Synthklang. Ein geladenes Sample kann trotzdem klingen.",
            _ => "Percussion mit eigenem Abklingen; Länge skaliert T60. MIDI-Note und Gate-Länge ändern diesen Synthklang nicht.",
        };
        json!({
            "klang": kind.name(), "parameter": parameters(kind), "huellkurve": envelope,
            "pegel": {"param":"pegelDb","name":"Stimmenpegel","einheit":"dB",
                "min":crate::audio::STIMME_MIN_DB,"max":crate::audio::STIMME_MAX_DB,"normalwert":0,
                "wirkung":"Stimmenpegel; -60 dB ist exakt stumm. Ein Preset setzt diesen Pegel mit."},
            "gate": matches!(kind, Bass | Acid | Pad | Lead),
            "polyphoniePool": crate::audio::MAX_POLY_STIMMEN,
            "polyphonie": "Projektzeitlinie und Klaviatur mit Instanzkennung nutzen den gemeinsamen Notenpool des Sequenzers; Poly/Mono/Legato/Glide je Spur. Das Schrittraster und Tasten ohne Instanzkennung spielen spurbezogen. Oszillatorzahl ist keine Polyphonie.",
            "sampleVorrang": "Ein geladenes Sample ersetzt den Synthklang dieser Spur; dessen Klangregler wirken dann nicht auf das Sample.",
        })
    }).collect()
}

/// Exakte, kanonisierte Zielwerte eines Presetwechsels, zusätzlich zu den Makros.
pub fn preset_parameters(preset: &crate::audio::presets::Preset) -> Vec<Value> {
    preset
        .art
        .regler()
        .iter()
        .zip(preset.regler())
        .map(|(param, value)| json!({"param": param.name(), "wert": value}))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{Sequenzer, Stimme};

    #[test]
    fn parameterwissen_deckt_alle_arten_und_46_presets_kanonisch_ab() {
        let catalog = catalog();
        assert_eq!(catalog.len(), Klangart::ALLE.len());
        assert_eq!(crate::audio::presets::PRESETS.len(), 46);
        assert_eq!(
            Klangart::ALLE
                .into_iter()
                .map(|kind| kind.regler().len())
                .sum::<usize>(),
            45
        );
        for (kind, description) in Klangart::ALLE.into_iter().zip(catalog) {
            let parameters = description["parameter"].as_array().unwrap();
            assert_eq!(parameters.len(), kind.regler().len());
            for (param, d) in kind.regler().iter().zip(parameters) {
                assert_eq!(d["platz"], param.index());
                assert_eq!(d["normalwert"], json!(param.vorgabe()));
                for value in [d["min"].as_f64().unwrap(), d["max"].as_f64().unwrap()] {
                    assert_eq!(f64::from(param.kanonisch(value as f32)), value);
                }
                assert!(!d["wirkung"].as_str().unwrap().is_empty());
                assert!(!d["einheit"].as_str().unwrap().is_empty());
            }
        }
        for preset in crate::audio::presets::PRESETS {
            assert_eq!(preset_parameters(preset).len(), preset.art.regler().len());
        }
    }

    fn render(kind: Klangart, changed: Option<(KlangParam, f32)>) -> Vec<f32> {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_stimmen_zahl(1);
        seq.setze_klang(Stimme::Kick, kind);
        for param in kind.regler() {
            seq.setze_klang_param(Stimme::Kick, *param, param.vorgabe());
        }
        if let Some((param, value)) = changed {
            seq.setze_klang_param(Stimme::Kick, param, value);
        }
        seq.setze_schritt(Stimme::Kick, 0, true);
        seq.setze_schritt_note(Stimme::Kick, 0, 48);
        seq.starte();
        (0..48_000).map(|_| seq.naechstes()).collect()
    }

    #[test]
    fn jeder_beschriebene_regler_aendert_den_nativen_klang() {
        for kind in Klangart::ALLE {
            let reference = render(kind, None);
            // Kontrolle: ohne Änderung bleibt derselbe DSP bitgleich.
            assert_eq!(reference, render(kind, None));
            for param in kind.regler() {
                let d = parameter(*param);
                let min = d["min"].as_f64().unwrap() as f32;
                let max = d["max"].as_f64().unwrap() as f32;
                let value = if param.vorgabe() == max { min } else { max };
                let changed = render(kind, Some((*param, value)));
                let difference: f64 = reference
                    .iter()
                    .zip(changed)
                    .map(|(a, b)| f64::from((a - b).abs()))
                    .sum();
                assert!(
                    difference > 1e-4,
                    "{}: {} ohne Wirkung",
                    kind.name(),
                    param.name()
                );
            }
        }
    }

    #[test]
    fn audit17_gespeicherter_parameter_wirkt_nach_dem_oeffnen_im_projektrender() {
        use crate::commands::Seqadresse;
        use crate::projekt::planung::compile_sequencer_render;
        use crate::server::AppState;

        // AppState als Testspiegel, kein Geräte- oder Engine-Start.
        let state = AppState::mit_audio("127.0.0.1:7796", None, None, true).unwrap();
        let mirror = state.seq(Seqadresse::Global);
        mirror.setze_seq_stimmen(1);
        mirror.setze_seq_klang(Stimme::Kick, Klangart::Sub);
        mirror.setze_seq_schritt(Stimme::Kick, 0, true);
        let snapshot = || {
            crate::server::seq_projekt::projekt_aus_spiegel(
                &state,
                Seqadresse::Global,
                "Parameterprobe",
                "parameterprobe",
            )
            .unwrap()
        };
        let original = snapshot();
        mirror.setze_seq_klang_param(Stimme::Kick, KlangParam::Tiefe, 1.8);
        let changed = snapshot();
        let folder = crate::testordner::Testordner::neu("parameterwissen");
        let file = folder.join("Parameterprobe.projekt.json");
        std::fs::write(&file, serde_json::to_vec(&changed).unwrap()).unwrap();
        let reopened = crate::projekt::migration::decode(
            &std::fs::read_to_string(&file).unwrap(),
            "parameterprobe",
        )
        .unwrap();
        assert_eq!(reopened.edit_revision, changed.edit_revision);
        assert_eq!(
            serde_json::to_value(&reopened.patterns).unwrap(),
            serde_json::to_value(&changed.patterns).unwrap()
        );
        let render = |project| {
            let plan = compile_sequencer_render(project, 1, crate::muster::BEAT_RATE).unwrap();
            crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap()
        };
        let before = render(&original);
        let after = render(&reopened);
        assert_eq!(
            after,
            render(&changed),
            "Speichern und Öffnen erhalten den Klang bitgleich"
        );
        assert_ne!(
            before, after,
            "Kontrolle: anderer Synthparameter muss im nativen Render wirken"
        );
        assert!(after.iter().all(|x| x.is_finite()));
        assert!(
            after.iter().any(|x| x.abs() > 1e-4),
            "keine stumme Kontrolle"
        );
    }
}
