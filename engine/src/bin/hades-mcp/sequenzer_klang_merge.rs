//! Klangübernahme nach demselben eingeschränkten Vertrag wie `seq-projekt.js`.
//! Die vollständige Live-Momentaufnahme ersetzt weder Noten noch Projekt-IDs.

use std::collections::{HashMap, HashSet};

use serde_json::{Value, json};

fn besitzer<'a>(
    projekt: &'a Value,
    deck: Option<&str>,
) -> Result<(&'a Value, &'a Value, Vec<usize>), String> {
    let owner = if let Some(deck) = deck {
        let adresse = crate::ws::deck_index(deck).ok_or("Die Deckadresse fehlt")?;
        projekt
            .get("decks")
            .and_then(Value::as_array)
            .and_then(|d| {
                d.iter()
                    .find(|d| d["address"].as_u64() == Some(adresse as u64))
            })
    } else {
        projekt.get("globalSequencer")
    }
    .ok_or("Der Sequenzerbesitzer fehlt")?;
    let state = owner
        .get(if deck.is_some() { "sequencer" } else { "state" })
        .filter(|s| s.is_object())
        .ok_or("Der Sequenzerzustand fehlt")?;
    let ids = owner
        .get("trackIds")
        .and_then(Value::as_array)
        .ok_or("Die Stimmenreihenfolge fehlt")?;
    let tracks = projekt
        .get("tracks")
        .and_then(Value::as_array)
        .ok_or("Die Instrumentenspuren fehlen")?;
    let mut spuren = Vec::new();
    for id in ids {
        let index = tracks
            .iter()
            .position(|t| t.get("id") == Some(id))
            .ok_or("Eine Instrumentenspur fehlt")?;
        if tracks[index]
            .pointer("/content/kind")
            .and_then(Value::as_str)
            == Some("instrument")
        {
            spuren.push(index);
        } else if deck.is_none() {
            return Err("Eine globale Sequenzerstimme ist kein Instrument".into());
        }
    }
    if spuren.is_empty() {
        return Err("Dieser Sequenzer hat keine Instrumentenspur".into());
    }
    if spuren.len() > crate::sequenzer::STIMMEN_ENGINE {
        return Err("Hoechstens 64 Instrumentenspuren sind erlaubt".into());
    }
    let muster = projekt
        .get("patterns")
        .and_then(Value::as_array)
        .ok_or("Die Muster fehlen")?;
    let ids = state
        .get("patternIds")
        .and_then(Value::as_array)
        .ok_or("Die Musterreihenfolge fehlt")?;
    if ids.iter().any(|id| {
        !muster
            .iter()
            .any(|m| m.get("id") == Some(id) && m["ownerId"] == owner["id"])
    }) {
        return Err("Eine Musterquelle dieses Sequenzers fehlt".into());
    }
    Ok((owner, state, spuren))
}

fn objekt(wert: &mut Value) -> &mut serde_json::Map<String, Value> {
    if !wert.is_object() {
        *wert = json!({});
    }
    wert.as_object_mut().expect("Objekt gerade angelegt")
}

fn mische(ziel: &mut Value, quelle: Option<&Value>) {
    if let Some(quelle) = quelle.and_then(Value::as_object) {
        objekt(ziel).extend(quelle.clone());
    }
}

/// Die Regler der Gerätestimmen je Klangart, wie sie die Engine lädt.
const GERAETE_REGLER: [(&str, &[&str]); 28] = [
    (
        "drumkick",
        &[
            "drum.accentAmount",
            "drum.decayT60Seconds",
            "kick.attackSemitones",
            "kick.clickAmount",
            "kick.colorHz",
            "kick.drive",
            "kick.sagSemitones",
            "kick.secondPulse",
            "kick.tuneHz",
        ],
    ),
    (
        "drumsnare",
        &[
            "drum.accentAmount",
            "drum.tuneSemitones",
            "snare.bodyDecayScale",
            "snare.bodyHighpassHz",
            "snare.bodyLevel",
            "snare.snappy",
            "snare.tone",
            "snare.wireDecayScale",
        ],
    ),
    (
        "drumtom",
        &["drum.accentAmount", "drum.decayScale", "tom.tuneHz"],
    ),
    (
        "drumrim",
        &["drum.accentAmount", "drum.decayScale", "drum.tuneSemitones"],
    ),
    (
        "drumclap",
        &["clap.spread", "clap.tailT60Seconds", "drum.accentAmount"],
    ),
    (
        "drumbell",
        &["drum.accentAmount", "drum.decayScale", "drum.tuneSemitones"],
    ),
    (
        "drumcymbal",
        &[
            "cymbal.tone",
            "drum.accentAmount",
            "drum.decayScale",
            "metal.circuit",
            "metal.tuneSemitones",
        ],
    ),
    (
        "drumhat",
        &[
            "drum.accentAmount",
            "hat.decayT60Seconds",
            "metal.circuit",
            "metal.tuneSemitones",
        ],
    ),
    (
        "acidladder",
        &[
            "acid.accentAmount",
            "acid.accentDecaySeconds",
            "acid.ampDecaySeconds",
            "acid.attackSeconds",
            "acid.bite",
            "acid.decaySeconds",
            "acid.driveArt",
            "acid.driveDb",
            "acid.driveTon",
            "acid.envOctaves",
            "acid.filterweg",
            "acid.kern",
            "acid.oscillator",
            "acid.overdriveDb",
            "acid.scream",
            "acid.slideTauSeconds",
            "acid.subLevel",
            "acid.sweepSpeed",
            "acid.tuneSemitones",
            "acid.velocity",
            "acid.waveform",
            "filter.baseHz",
            "filter.keyTrack",
            "filter.resonance",
        ],
    ),
    (
        "monoota",
        &[
            "filter.baseHz",
            "filter.keyTrack",
            "filter.resonance",
            "lethe.accent",
            "lethe.age",
            "lethe.attackSeconds",
            "lethe.bassHold",
            "lethe.decaySeconds",
            "lethe.driveDb",
            "lethe.envOctaves",
            "lethe.feedback",
            "lethe.filterAttackSeconds",
            "lethe.filterDecaySeconds",
            "lethe.filterEnvMode",
            "lethe.filterReleaseSeconds",
            "lethe.filterSlope",
            "lethe.filterSustain",
            "lethe.glideMode",
            "lethe.glideSeconds",
            "lethe.lfoDamping",
            "lethe.lfoFilter",
            "lethe.lfoPitch",
            "lethe.lfoRateHz",
            "lethe.lfoRestart",
            "lethe.lfoSync",
            "lethe.lfoWave",
            "lethe.noiseLevel",
            "lethe.osc2Level",
            "lethe.osc2Semitones",
            "lethe.oscillator",
            "lethe.phaseMode",
            "lethe.pitchEnvSeconds",
            "lethe.pitchEnvSemitones",
            "lethe.pulseLevel",
            "lethe.pulseWidth",
            "lethe.pwmDepth",
            "lethe.releaseSeconds",
            "lethe.sawLevel",
            "lethe.subLevel",
            "lethe.subMode",
            "lethe.sustain",
            "lethe.swarm",
            "lethe.syncEnvSemitones",
            "lethe.syncSemitones",
            "lethe.tuneSemitones",
            "lethe.vcaMode",
            "lethe.velocityAmount",
        ],
    ),
    (
        "vcokick",
        &[
            "drum.accentAmount",
            "drum.decayT60Seconds",
            "vcokick.attackAmount",
            "vcokick.attackHz",
            "vcokick.colorHz",
            "vcokick.curveBend1",
            "vcokick.curveBend2",
            "vcokick.curveBend3",
            "vcokick.curveBend4",
            "vcokick.curveMode",
            "vcokick.curveSemitones2",
            "vcokick.curveSemitones3",
            "vcokick.curveSemitones4",
            "vcokick.curveTime2",
            "vcokick.curveTime3",
            "vcokick.curveTime4",
            "vcokick.driveDb",
            "vcokick.driveMode",
            "vcokick.followNote",
            "vcokick.highpassHz",
            "vcokick.holdMs",
            "vcokick.shape",
            "vcokick.snapMs",
            "vcokick.snapSemitones",
            "vcokick.sweepCurve",
            "vcokick.sweepMs",
            "vcokick.sweepSemitones",
            "vcokick.tuneHz",
        ],
    ),
    (
        "kickrumble",
        &[
            "drum.accentAmount",
            "rumble.driveDb",
            "rumble.duckAmount",
            "rumble.lengthT60Seconds",
            "rumble.lowpassHz",
            "rumble.offsetSeconds",
            "rumble.returnSeconds",
            "rumble.tuneHz",
        ],
    ),
    (
        "vcosnare",
        &[
            "drum.accentAmount",
            "drum.tuneSemitones",
            "vcosnare.bendSemitones",
            "vcosnare.bodyDecayScale",
            "vcosnare.driveDb",
            "vcosnare.snappy",
            "vcosnare.tone",
            "vcosnare.wireDecayScale",
        ],
    ),
    (
        "roomclap",
        &[
            "drum.accentAmount",
            "drum.tuneSemitones",
            "roomclap.bite",
            "roomclap.driveDb",
            "roomclap.roomAmount",
            "roomclap.roomDampHz",
            "roomclap.roomHighpassHz",
            "roomclap.roomPredelayMs",
            "roomclap.roomT60Seconds",
            "roomclap.spread",
            "roomclap.tailT60Seconds",
            "roomclap.toneHz",
        ],
    ),
    (
        "vcotom",
        &[
            "drum.accentAmount",
            "drum.decayScale",
            "vcotom.attackAmount",
            "vcotom.driveDb",
            "vcotom.sweepSemitones",
            "vcotom.tuneHz",
        ],
    ),
    (
        "threerim",
        &[
            "drum.accentAmount",
            "drum.decayScale",
            "drum.tuneSemitones",
            "threerim.driveDb",
        ],
    ),
    (
        "tablehat",
        &[
            "drum.accentAmount",
            "drum.decayT60Seconds",
            "metal.grit",
            "metal.highpassHz",
            "metal.holdMs",
            "metal.table",
            "metal.tuneSemitones",
        ],
    ),
    (
        "tablecymbal",
        &[
            "drum.accentAmount",
            "drum.decayT60Seconds",
            "metal.grit",
            "metal.highpassHz",
            "metal.holdMs",
            "metal.table",
            "metal.tuneSemitones",
        ],
    ),
    (
        "tuttipoly",
        &[
            "amp.attackSeconds",
            "amp.decaySeconds",
            "amp.levelDb",
            "amp.releaseSeconds",
            "amp.sustain",
            "filter.baseHz",
            "filter.lowCutHz",
            "filter.resonance",
            "hekate.articulation",
            "hekate.brass",
            "hekate.choir",
            "hekate.impact",
            "hekate.octaveDown",
            "hekate.octaveUp",
            "hekate.strings",
            "hekate.swellBars",
            "hekate.swellDepth",
            "pitch.transposeSemitones",
            "sample.color",
            "sample.dynamics",
            "sample.motion",
            "sample.players",
            "sample.velocity",
            "sample.warmth",
            "sample.width",
        ],
    ),
    (
        "slicepoly",
        &[
            "amp.attackSeconds",
            "amp.levelDb",
            "amp.releaseSeconds",
            "filter.baseHz",
            "filter.lowCutHz",
            "filter.resonance",
            "formant.transposeSemitones",
            "pitch.transposeSemitones",
            "sample.velocity",
            "sample.width",
            "slice.crush",
            "slice.gate",
            "slice.hold",
            "slice.length",
            "slice.loopBars",
            "slice.mode",
            "slice.mono",
            "slice.reverse",
            "slice.select",
            "slice.singers",
            "slice.start",
            "slice.stretch",
            "slice.stutter",
            "vibrato.cents",
            "vibrato.rateHz",
            "voice.breath",
            "voice.harmony",
            "voice.harmonyLevel",
            "voice.natural",
            "voice.root",
            "voice.rough",
            "voice.scale",
            "voice.sibilance",
            "voice.tune",
        ],
    ),
    (
        "tensionstring",
        &[
            "filter.baseHz",
            "filter.resonance",
            "tantalos.decaySeconds",
            "tantalos.driveDb",
            "tantalos.pluck",
            "tantalos.relaxSeconds",
            "tantalos.spring",
            "tantalos.springSync",
            "tantalos.sustain",
            "tantalos.tensionSemitones",
            "tantalos.width",
        ],
    ),
    (
        "phasepoly",
        &[
            "empusa.bite",
            "empusa.biteSeconds",
            "empusa.body",
            "empusa.decaySeconds",
            "empusa.rebite",
            "empusa.rough",
            "empusa.shotSemitones",
            "empusa.tooth",
            "empusa.width",
            "filter.baseHz",
            "filter.resonance",
            "glide.seconds",
        ],
    ),
    (
        "bankpoly",
        &[
            "amp.attackSeconds",
            "amp.decaySeconds",
            "amp.levelDb",
            "amp.releaseSeconds",
            "amp.sustain",
            "filter.baseHz",
            "filter.envOctaves",
            "filter.lowCutHz",
            "filter.resonance",
            "glide.seconds",
            "pitch.transposeSemitones",
            "sample.air",
            "sample.bank",
            "sample.bite",
            "sample.cast",
            "sample.choke",
            "sample.color",
            "sample.colorSeconds",
            "sample.colorTarget",
            "sample.dynamics",
            "sample.hit",
            "sample.motion",
            "sample.players",
            "sample.releaseLayer",
            "sample.sizeSemitones",
            "sample.startMode",
            "sample.syllable",
            "sample.syllableLevel",
            "sample.velocity",
            "sample.velocityColor",
            "sample.vowel1",
            "sample.vowel2",
            "sample.vowel3",
            "sample.vowel4",
            "sample.vowelSync",
            "sample.warmth",
            "sample.width",
            "vibrato.cents",
            "vibrato.rateHz",
        ],
    ),
    (
        "supersawpoly",
        &[
            "elysion.age",
            "elysion.attackSeconds",
            "elysion.decaySeconds",
            "elysion.detune",
            "elysion.envOctaves",
            "elysion.envVelocity",
            "elysion.filterAttackSeconds",
            "elysion.filterDecaySeconds",
            "elysion.filterMode",
            "elysion.filterSustain",
            "elysion.layer",
            "elysion.layerLevel",
            "elysion.lfoRateHz",
            "elysion.lowCutHz",
            "elysion.mischweg",
            "elysion.mix",
            "elysion.open",
            "elysion.releaseSeconds",
            "elysion.sustain",
            "elysion.transposeSemitones",
            "elysion.velocity",
            "elysion.vibratoCents",
            "elysion.vibratoDelaySeconds",
            "elysion.width",
            "filter.baseHz",
            "filter.keyTrack",
            "filter.resonance",
        ],
    ),
    (
        "wavepoly",
        &[
            "amp.attackSeconds",
            "amp.decaySeconds",
            "amp.releaseSeconds",
            "amp.sustain",
            "filter.baseHz",
            "filter.envOctaves",
            "filter.keyTrack",
            "filter.resonance",
            "glide.seconds",
            "phlegethon.detune",
            "phlegethon.driveDb",
            "phlegethon.filter2Amount",
            "phlegethon.filter2Mode",
            "phlegethon.filter2Position",
            "phlegethon.filterMode",
            "phlegethon.lfo1Position",
            "phlegethon.lfo1RateHz",
            "phlegethon.lfo1Sync",
            "phlegethon.lfo1Wave",
            "phlegethon.lfo2Depth",
            "phlegethon.lfo2RateHz",
            "phlegethon.lfo2Sync",
            "phlegethon.lfo2Target",
            "phlegethon.lfo2Wave",
            "phlegethon.mix",
            "phlegethon.moveAttackSeconds",
            "phlegethon.moveDecaySeconds",
            "phlegethon.movePosition",
            "phlegethon.moveSustain",
            "phlegethon.moveWarp",
            "phlegethon.noiseLevel",
            "phlegethon.osc2Semitones",
            "phlegethon.outputDriveDb",
            "phlegethon.position1",
            "phlegethon.position2",
            "phlegethon.subLevel",
            "phlegethon.subMode",
            "phlegethon.table1",
            "phlegethon.table2",
            "phlegethon.unison",
            "phlegethon.velocity",
            "phlegethon.velocityFilter",
            "phlegethon.velocityPosition",
            "phlegethon.voiceMode",
            "phlegethon.warp",
            "phlegethon.warpMode",
            "phlegethon.width",
            "pitch.transposeSemitones",
        ],
    ),
    (
        "fxsweep",
        &[
            "amp.attackSeconds",
            "amp.endDb",
            "amp.startDb",
            "amp.tailDamp",
            "amp.tailSeconds",
            "filter.endHz",
            "filter.keyTrack",
            "filter.lowCutHz",
            "filter.mode",
            "filter.resonance",
            "filter.startHz",
            "mod.depth",
            "mod.divEnd",
            "mod.divStart",
            "mod.rateEndHz",
            "mod.rateStartHz",
            "noise.color",
            "styx.curve",
            "styx.driveDb",
            "styx.hand",
            "styx.shape",
            "styx.timeBars",
            "styx.timeSeconds",
            "styx.velocityAmount",
            "styx.width",
        ],
    ),
    (
        "fxtone",
        &[
            "amp.attackSeconds",
            "amp.endDb",
            "amp.startDb",
            "amp.tailDamp",
            "amp.tailSeconds",
            "filter.endHz",
            "filter.lowCutHz",
            "filter.resonance",
            "filter.startHz",
            "mod.depth",
            "mod.divEnd",
            "mod.divStart",
            "mod.rateEndHz",
            "mod.rateStartHz",
            "styx.curve",
            "styx.driveDb",
            "styx.hand",
            "styx.timeBars",
            "styx.timeSeconds",
            "styx.velocityAmount",
            "styx.width",
            "tone.detuneCents",
            "tone.spread",
            "tone.startSemitones",
            "tone.wave",
        ],
    ),
    (
        "fximpact",
        &[
            "filter.endHz",
            "filter.lowCutHz",
            "filter.resonance",
            "filter.startHz",
            "hit.body",
            "hit.click",
            "hit.decaySeconds",
            "hit.driveDb",
            "hit.level",
            "hit.pitchSeconds",
            "hit.pitchSemitones",
            "noise.attackSeconds",
            "noise.color",
            "noise.level",
            "styx.curve",
            "styx.timeSeconds",
            "styx.velocityAmount",
            "styx.width",
        ],
    ),
];

/// Klangarten, die ihre Aufnahme selbst lesen, und was sie davon neben ihren Reglern tragen: Objekt und Liste, keine
/// Zahlen. Dieselbe Tafel wie `SEQ_MATERIAL` in `ui/js/seq-projekt.js`.
const MATERIAL: [(&str, &[&str]); 1] = [("slicepoly", &["sampleAusschnitt", "schnipsel"])];

fn materialfelder(name: &str) -> &'static [&'static str] {
    MATERIAL
        .iter()
        .find(|(art, _)| *art == name)
        .map_or(&[], |&(_, felder)| felder)
}

/// Die Spuren, die einem Gerät gehören: ihre Kennungen aus `extensions.beatgeraete`.
fn geraete_spuren(projekt: &Value) -> HashSet<String> {
    projekt
        .pointer("/extensions/beatgeraete/liste")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|geraet| geraet.get("rollen").and_then(Value::as_array))
        .flatten()
        .filter_map(|rolle| rolle.get("spur").and_then(Value::as_str))
        .map(str::to_string)
        .collect()
}

/// Warum der Klang der Engine nicht in `projekt` gehört, oder `None`, wenn er aus ihm stammt. `traeger` ist, was
/// `klangHerkunft` nennt: der Spiegel oder der Projektkontext; eine Engine ohne das Feld gilt als passend. Dieselbe
/// Regel wie `seqKlangHerkunftPruefen` in `ui/js/seq-projekt.js`.
pub(crate) fn klang_fremd(traeger: &Value, projekt: &str) -> Option<String> {
    let herkunft = traeger.get("klangHerkunft")?;
    match herkunft.get("projekt").and_then(Value::as_str) {
        Some(name) if name == projekt => None,
        Some(name) => Some(format!(
            "Der Klang an dieser Adresse stammt aus dem Projekt \"{name}\", nicht aus \"{projekt}\""
        )),
        None => {
            Some("Die Engine trägt an dieser Adresse noch keinen Klang aus einem Projekt".into())
        }
    }
}

/// Eine Gerätestimme behält nur Zahlen aus ihrer Tafel. Der Spiegel der Engine trägt an jeder
/// Stimme auch die alten Klangregler (`abfall`, `presetId: null` …); in eine Gerätespur übernommen,
/// ließen sie das Laden des ganzen Projekts scheitern, und die Geräte schwiegen. Andere Klangarten
/// bleiben unberührt.
fn geraete_parameter_bereinigen(instrument: &mut Value) {
    let Some(name) = instrument.get("name").and_then(Value::as_str) else {
        return;
    };
    let Some(&(_, erlaubt)) = GERAETE_REGLER.iter().find(|(art, _)| *art == name) else {
        return;
    };
    let material = materialfelder(name);
    if let Some(parameter) = instrument
        .get_mut("parameters")
        .and_then(Value::as_object_mut)
    {
        parameter.retain(|kennung, wert| {
            material.contains(&kennung.as_str())
                || (erlaubt.contains(&kennung.as_str())
                    && wert.as_f64().is_some_and(f64::is_finite))
        });
    }
}

/// Die Kanalregler des Spiegels. `geraet`: eine Gerätespur — ihr Pegel gehört dem Gerät, und was der Spiegel nicht
/// trägt, wird nicht angelegt.
fn kanal_uebernehmen(track: &mut Value, live: &Value, geraet: bool) {
    let Some(live_channel) = live.get("channel").filter(|v| v.is_object()) else {
        return;
    };
    let channel = &mut track["channel"];
    objekt(channel);
    for key in ["gainDb", "eq", "isolator", "effectSend"] {
        if geraet && key == "gainDb" {
            continue;
        }
        if let Some(wert) = live_channel.get(key) {
            channel[key] = wert.clone();
        }
    }
    if let Some(filter) = live_channel.get("filter").filter(|v| v.is_object()) {
        objekt(&mut channel["filter"]);
        for key in ["position", "resonance", "kind"] {
            if let Some(wert) = filter.get(key) {
                channel["filter"][key] = wert.clone();
            }
        }
    }
    if let Some(alt) = live_channel
        .get("legacyParameters")
        .filter(|v| v.is_object())
    {
        mische(&mut channel["legacyParameters"], Some(alt));
    }
}

fn sample_quelle(
    id: Option<&Value>,
    quellen: &mut Vec<Value>,
    snapshot: &Value,
    ids: &mut HashMap<String, Value>,
) -> Result<Value, String> {
    let Some(id) = id.filter(|id| !id.is_null()).and_then(Value::as_str) else {
        return Ok(Value::Null);
    };
    if let Some(zugeordnet) = ids.get(id) {
        return Ok(zugeordnet.clone());
    }
    let original = snapshot
        .get("sources")
        .and_then(Value::as_array)
        .and_then(|q| q.iter().find(|q| q["id"].as_str() == Some(id)))
        .ok_or("Die gespiegelte Samplequelle fehlt")?;
    if let Some(gleich) = quellen
        .iter()
        .find(|q| q.get("location") == original.get("location"))
    {
        let zugeordnet = gleich["id"].clone();
        ids.insert(id.to_string(), zugeordnet.clone());
        return Ok(zugeordnet);
    }
    let mut neu = original.clone();
    let mut suffix = 0;
    while quellen.iter().any(|q| q["id"] == neu["id"]) || ids.values().any(|v| v == &neu["id"]) {
        suffix += 1;
        neu["id"] = json!(format!("{id}:{suffix}"));
    }
    let zugeordnet = neu["id"].clone();
    ids.insert(id.to_string(), zugeordnet.clone());
    if neu.pointer("/origin/kind").and_then(Value::as_str) == Some("derived") {
        let urspruenge = neu
            .pointer("/origin/sourceIds")
            .and_then(Value::as_array)
            .ok_or("Die Ursprungsquellen der Sampleableitung fehlen")?
            .clone();
        let remap = urspruenge
            .iter()
            .map(|q| sample_quelle(Some(q), quellen, snapshot, ids))
            .collect::<Result<Vec<_>, _>>()?;
        neu["origin"]["sourceIds"] = json!(remap);
    }
    quellen.push(neu);
    Ok(zugeordnet)
}

pub(crate) fn klang_uebernehmen(
    projekt: &Value,
    snapshot: &Value,
    deck: Option<&str>,
) -> Result<Value, String> {
    let (owner, _, mut ziel) = besitzer(projekt, deck)?;
    let owner_id = owner["id"].clone();
    let (_, live_state, quelle) = besitzer(snapshot, deck)?;
    let live_tracks = snapshot["tracks"].as_array().ok_or("Live-Spuren fehlen")?;
    let geraete = geraete_spuren(projekt);
    if quelle.len() < ziel.len() {
        return Err(
            "Die Anzahl der Instrumentenspuren passt nicht zum geöffneten Sequenzerprojekt".into(),
        );
    }
    let mut p = projekt.clone();
    // Eine bloße Altformat-Auffüllung erweitert kein kleines Projekt.
    if quelle.len() > 16
        || quelle
            .iter()
            .skip(ziel.len())
            .any(|i| live_tracks[*i]["enabled"] == true)
    {
        for live_index in quelle.iter().skip(ziel.len()) {
            let basis = format!(
                "{}:track:{}",
                owner_id.as_str().ok_or("Besitzerkennung fehlt")?,
                ziel.len()
            );
            let id = freie_id(&p, &basis);
            let mut track = live_tracks[*live_index].clone();
            track["id"] = json!(id);
            track["deckId"] = if deck.is_some() {
                owner_id.clone()
            } else {
                Value::Null
            };
            if track["channel"].is_object() {
                track["channel"]["effects"] = json!([]);
            }
            let tracks = p["tracks"].as_array_mut().ok_or("Zielspuren fehlen")?;
            ziel.push(tracks.len());
            tracks.push(track);
            let owner = if let Some(deck) = deck {
                let adresse = crate::ws::deck_index(deck).ok_or("Deckadresse fehlt")?;
                p["decks"]
                    .as_array_mut()
                    .and_then(|d| {
                        d.iter_mut()
                            .find(|d| d["address"].as_u64() == Some(adresse as u64))
                    })
                    .ok_or("Zieldeck fehlt")?
            } else {
                &mut p["globalSequencer"]
            };
            owner["trackIds"]
                .as_array_mut()
                .ok_or("Stimmenreihenfolge fehlt")?
                .push(json!(id));
            let root_id = p["rootArrangementId"].clone();
            if let Some(root) = p["arrangements"]
                .as_array_mut()
                .and_then(|a| a.iter_mut().find(|a| a["id"] == root_id))
            {
                root["trackIds"]
                    .as_array_mut()
                    .ok_or("Arrangementspuren fehlen")?
                    .push(json!(id));
            }
            let route_id = freie_id(&p, &format!("{id}:route"));
            if p["routes"].is_null() {
                p["routes"] = json!([]);
            }
            p["routes"]
                .as_array_mut()
                .ok_or("Routen fehlen")?
                .push(json!({
                    "id":route_id,"from":{"kind":"track","id":id},
                    "to":{"kind":if deck.is_some() {"deck"} else {"globalSequencer"},"id":owner_id},
                    "gainDb":0,"enabled":true,"preFader":false
                }));
        }
    }
    let mut quellen = p
        .get("sources")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut quellen_ids = HashMap::new();
    for (index, live_index) in ziel.iter().zip(&quelle) {
        let live = &live_tracks[*live_index];
        // Klang, Schalter und Pegel einer Gerätespur gehören dem Gerät: Sie bleiben, wie sie in der Datei stehen.
        if p["tracks"][*index]["id"]
            .as_str()
            .is_some_and(|id| geraete.contains(id))
        {
            kanal_uebernehmen(&mut p["tracks"][*index], live, true);
            continue;
        }
        let klang = live
            .pointer("/content/instrument")
            .filter(|v| v.is_object())
            .ok_or("Das Live-Instrument fehlt")?;
        let sample = sample_quelle(
            klang.get("sampleSourceId"),
            &mut quellen,
            snapshot,
            &mut quellen_ids,
        )?;
        let track = &mut p["tracks"][*index];
        let instrument = &mut track["content"]["instrument"];
        // Eine Stimme, die ihre Aufnahme selbst liest: Der Spiegel nennt weder Quelle noch Ausschnitt. Beides bleibt, wie
        // es in der Datei steht.
        let material = instrument.get("name") == klang.get("name")
            && klang
                .get("name")
                .and_then(Value::as_str)
                .is_some_and(|name| !materialfelder(name).is_empty());
        if snapshot.pointer("/extensions/seqArbeitsplatz/spielweisenGespeichert")
            == Some(&Value::Bool(true))
        {
            for key in ["voiceMode", "voiceLimit", "glideMs"] {
                instrument[key] = klang[key].clone();
            }
        }
        for key in ["name", "chokeGroup", "noteMode"] {
            instrument[key] = klang.get(key).cloned().unwrap_or(Value::Null);
        }
        if !material || !sample.is_null() {
            instrument["sampleSourceId"] = sample;
        }
        mische(&mut instrument["parameters"], klang.get("parameters"));
        if !material
            && klang
                .get("parameters")
                .and_then(|p| p.get("sampleAusschnitt"))
                .is_none()
        {
            objekt(&mut instrument["parameters"]).remove("sampleAusschnitt");
        }
        // Heilt auch eine Datei, in die ein älterer Stand fremde Regler geschrieben hat.
        geraete_parameter_bereinigen(instrument);
        track["enabled"] = live.get("enabled").cloned().unwrap_or(Value::Bool(false));
        kanal_uebernehmen(track, live, false);
    }
    p["sources"] = json!(quellen);
    // `gainDb` bleibt, wie es im Projekt steht: Der Hörpegel gehört dem Hörer.
    if let Some(groove) = live_state.get("groove").filter(|g| g.is_object()) {
        let state = if let Some(deck) = deck {
            let adresse = crate::ws::deck_index(deck).ok_or("Die Deckadresse fehlt")?;
            p["decks"]
                .as_array_mut()
                .and_then(|d| {
                    d.iter_mut()
                        .find(|d| d["address"].as_u64() == Some(adresse as u64))
                })
                .ok_or("Das Zieldeck fehlt")?
                .get_mut("sequencer")
                .ok_or("Der Zielsequenzer fehlt")?
        } else {
            &mut p["globalSequencer"]["state"]
        };
        state["groove"] = groove.clone();
    }
    if let Some(kanalzug) = snapshot
        .pointer("/extensions/seqArbeitsplatz/kanalzug")
        .filter(|v| !v.is_null())
    {
        objekt(&mut p["extensions"]);
        let platz = &mut p["extensions"]["seqArbeitsplatz"];
        objekt(platz);
        platz["adresse"] = json!(deck.unwrap_or("global"));
        platz["kanalzug"] = kanalzug.clone();
    }
    Ok(p)
}

/// Auch Noten, Effekte und fremde Besitzer können schon eine Kennung tragen.
fn freie_id(projekt: &Value, basis: &str) -> String {
    fn belegt(wert: &Value, id: &str) -> bool {
        match wert {
            Value::Object(o) => {
                o.get("id").and_then(Value::as_str) == Some(id) || o.values().any(|v| belegt(v, id))
            }
            Value::Array(a) => a.iter().any(|v| belegt(v, id)),
            _ => false,
        }
    }
    let mut id = basis.to_string();
    let mut suffix = 0;
    while belegt(projekt, &id) {
        suffix += 1;
        id = format!("{basis}:{suffix}");
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projekt() -> Value {
        json!({"id":"behalten","editRevision":3,"sources":[{"id":"sample","location":"alt.wav"}],
            "globalSequencer":{"id":"seq","trackIds":["t1"],"state":{"patternIds":["p1"],"gainDb":-6,"playing":true}},
            "tracks":[{"id":"t1","name":"Mein Bass","enabled":true,"content":{"kind":"instrument","instrument":{
                "name":"sub","noteMode":"gate","rootNote":31,"voiceMode":"mono","voiceLimit":5,"glideMs":71,
                "sampleSourceId":"sample","parameters":{"eigenerWert":0.3,"sampleAusschnitt":{"vonS":2},"preset":"alt"}}},
                "channel":{"gainDb":-9,"routing":{"output":"bewahren"},"filter":{"position":0.1,"eigenerFilter":7},"legacyParameters":{"eigener":2}}}],
            "patterns":[{"id":"p1","ownerId":"seq","length":{"tick":7680,"subTick":17},"notes":[{"id":"n1","trackId":"t1","pitch":31,"velocity":99,"start":{"tick":17,"subTick":100},"duration":{"tick":1400,"subTick":9}}]}],
            "extensions":{"eigene":true,"seqArbeitsplatz":{"andere":9}}})
    }

    fn live() -> Value {
        let mut live = projekt();
        live["id"] = json!("live-snapshot");
        live["globalSequencer"]["state"]["playing"] = json!(false);
        live["globalSequencer"]["state"]["gainDb"] = json!(-12);
        live["globalSequencer"]["state"]["groove"] = json!({"swing":0.4,"humanize":0.2});
        live["tracks"][0]["id"] = json!("live-track");
        live["globalSequencer"]["trackIds"] = json!(["live-track"]);
        live["tracks"][0]["content"]["instrument"] = json!({"name":"bass","noteMode":"oneShot","chokeGroup":2,
            "rootNote":60,"voiceMode":"poly","voiceLimit":16,"glideMs":0,"sampleSourceId":"sample",
            "parameters":{"preset":"bass-rau","klang":"bass","druck":0.8}});
        live["tracks"][0]["channel"] = json!({"gainDb":-15,"effectSend":0.2,"routing":{"output":"nicht-kopieren"},
            "filter":{"position":-0.4,"resonance":0.7,"kind":"highPass","eigenerFilter":999},"legacyParameters":{"tone":0.4}});
        live["extensions"]["seqArbeitsplatz"]["kanalzug"] = json!({"seqEqLow":0.5});
        live
    }

    #[test]
    fn klangmerge_bewahrt_noten_identitaet_transport_und_nicht_gespiegelte_spielweise() {
        let vorher = projekt();
        let live = live();
        let nachher = klang_uebernehmen(&vorher, &live, None).unwrap();
        assert_eq!(nachher["id"], vorher["id"]);
        assert_eq!(nachher["patterns"], vorher["patterns"]);
        assert_eq!(nachher["globalSequencer"]["state"]["playing"], true);
        assert_eq!(
            nachher["globalSequencer"]["state"]["gainDb"], -6,
            "der Hörpegel geht nicht ins Stück"
        );
        assert_eq!(
            nachher["globalSequencer"]["state"]["groove"],
            live["globalSequencer"]["state"]["groove"]
        );
        assert_eq!(
            nachher["globalSequencer"]["trackIds"],
            vorher["globalSequencer"]["trackIds"]
        );
        let track = &nachher["tracks"][0];
        assert_eq!(track["id"], "t1");
        assert_eq!(track["name"], "Mein Bass");
        let instrument = &track["content"]["instrument"];
        assert_eq!(instrument["rootNote"], 31);
        assert_eq!(instrument["voiceMode"], "mono");
        assert_eq!(instrument["voiceLimit"], 5);
        assert_eq!(instrument["glideMs"], 71);
        assert_eq!(instrument["parameters"]["eigenerWert"], 0.3);
        assert_eq!(instrument["parameters"]["preset"], "bass-rau");
        assert!(instrument["parameters"].get("sampleAusschnitt").is_none());
        assert_eq!(
            track["channel"]["routing"],
            vorher["tracks"][0]["channel"]["routing"]
        );
        assert_eq!(track["channel"]["filter"]["eigenerFilter"], 7);
        assert_eq!(track["channel"]["legacyParameters"]["eigener"], 2);
        assert_eq!(track["channel"]["legacyParameters"]["tone"], 0.4);
        assert_eq!(nachher["extensions"]["seqArbeitsplatz"]["andere"], 9);
        assert_eq!(
            nachher["extensions"]["seqArbeitsplatz"]["kanalzug"]["seqEqLow"],
            0.5
        );
        assert_eq!(projekt(), vorher, "Die Eingabe bleibt eine reine Quelle");
    }

    #[test]
    fn klangmerge_remappt_samples_mit_kollision_ableitung_und_vorhandenem_dateipfad() {
        let vorher = projekt();
        let mut live = live();
        live["sources"] = json!([
            {"id":"sample","location":"neu.wav","origin":{"kind":"derived","sourceIds":["ursprung"]}},
            {"id":"ursprung","location":"alt.wav"}]);
        let nachher = klang_uebernehmen(&vorher, &live, None).unwrap();
        assert_eq!(nachher["sources"].as_array().unwrap().len(), 2);
        assert_eq!(
            nachher["tracks"][0]["content"]["instrument"]["sampleSourceId"],
            "sample:1"
        );
        assert_eq!(
            nachher["sources"][1]["origin"]["sourceIds"],
            json!(["sample"])
        );
        assert_eq!(nachher["sources"][0], vorher["sources"][0]);
    }

    #[test]
    fn klangmerge_deck_audio_spuren_verschieben_keine_stimmen_und_fremde_bleiben() {
        let mut vorher = projekt();
        let audio = json!({"id":"audio","content":{"kind":"audio"}});
        vorher["tracks"]
            .as_array_mut()
            .unwrap()
            .insert(0, audio.clone());
        vorher["decks"] = json!([{"id":"seq","address":1,"trackIds":["audio","t1"],"sequencer":vorher["globalSequencer"]["state"].clone()}]);
        vorher["globalSequencer"] = Value::Null;
        let mut live = live();
        live["decks"] = json!([{"id":"seq","address":1,"trackIds":["live-track"],"sequencer":live["globalSequencer"]["state"].clone()}]);
        live["globalSequencer"] = Value::Null;
        let nachher = klang_uebernehmen(&vorher, &live, Some("b")).unwrap();
        assert_eq!(nachher["tracks"][0], audio);
        assert_eq!(
            nachher["tracks"][1]["content"]["instrument"]["name"],
            "bass"
        );
        assert_eq!(nachher["decks"][0]["trackIds"], json!(["audio", "t1"]));
        assert_eq!(nachher["patterns"], vorher["patterns"]);
        assert_eq!(nachher["extensions"]["seqArbeitsplatz"]["adresse"], "b");
    }

    #[test]
    fn klangmerge_fehlende_samplequelle_lehnt_ab_und_zusaetzliche_stimme_waechst() {
        let mut live = live();
        live["sources"] = json!([]);
        assert!(klang_uebernehmen(&projekt(), &live, None).is_err());
        live = self::live();
        let mut extra = live["tracks"][0].clone();
        extra["id"] = json!("extra");
        live["tracks"].as_array_mut().unwrap().push(extra);
        live["globalSequencer"]["trackIds"]
            .as_array_mut()
            .unwrap()
            .push(json!("extra"));
        let erweitert = klang_uebernehmen(&projekt(), &live, None).unwrap();
        assert_eq!(
            erweitert["globalSequencer"]["trackIds"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(erweitert["routes"][0]["to"]["id"], "seq");
        live["tracks"][1]["enabled"] = json!(false);
        assert!(klang_uebernehmen(&projekt(), &live, None).is_ok());
    }

    #[test]
    fn mcp_seq64_klangmerge_waechst_bis_64_bewahrt_ids_und_lehnt_65_ab() {
        let vorher = projekt();
        for voices in [16, 17, 31, 32, 33, 63, 64, 65] {
            let mut live = live();
            for i in 1..voices {
                let mut track = live["tracks"][0].clone();
                track["id"] = json!(format!("live-{i}"));
                live["tracks"].as_array_mut().unwrap().push(track);
                live["globalSequencer"]["trackIds"]
                    .as_array_mut()
                    .unwrap()
                    .push(json!(format!("live-{i}")));
            }
            let merged = klang_uebernehmen(&vorher, &live, None);
            if voices == 65 {
                assert!(merged.unwrap_err().contains("64"));
            } else {
                let p = merged.unwrap();
                assert_eq!(p["patterns"], vorher["patterns"]);
                assert_eq!(p["tracks"][0]["id"], "t1");
                assert_eq!(
                    p["globalSequencer"]["trackIds"].as_array().unwrap().len(),
                    voices
                );
                assert_eq!(p["routes"].as_array().unwrap().len(), voices - 1);
                assert_eq!(klang_uebernehmen(&p, &live, None).unwrap(), p);
            }
        }
    }

    #[test]
    fn klangmerge_geraetestimme_behaelt_nur_zahlen_aus_ihrer_tafel() {
        let mut vorher = projekt();
        vorher["tracks"][0]["content"]["instrument"]["name"] = json!("drumkick");
        vorher["tracks"][0]["content"]["instrument"]["parameters"] =
            json!({"kick.tuneHz":52,"abfall":0.2,"presetId":null});
        let mut live = live();
        live["tracks"][0]["content"]["instrument"]["name"] = json!("drumkick");
        live["tracks"][0]["content"]["instrument"]["parameters"] = json!({"kick.tuneHz":48,
            "drum.accentAmount":1,"drum.decayScale":0.6,"kick.clickAmount":"laut","abfall":0.2,
            "sustain":false,"presetId":null,"sampleTonhoehe":0});
        let nachher = klang_uebernehmen(&vorher, &live, None).unwrap();
        assert_eq!(
            nachher["tracks"][0]["content"]["instrument"]["parameters"],
            json!({"kick.tuneHz":48,"drum.accentAmount":1}),
            "alte Regler, presetId, ein Regler der Tom-Tafel und ein Wort fallen weg"
        );
        // Kontrolle: Eine Stimme ohne Gerät behält alte und freie Regler.
        let ohne = klang_uebernehmen(&projekt(), &self::live(), None).unwrap();
        let parameter = &ohne["tracks"][0]["content"]["instrument"]["parameters"];
        assert_eq!(parameter["druck"], 0.8);
        assert_eq!(parameter["eigenerWert"], 0.3);
    }

    #[test]
    fn klangmerge_laesst_material_einer_aufnahmestimme_stehen() {
        let mut vorher = projekt();
        vorher["tracks"][0]["content"]["instrument"]["name"] = json!("slicepoly");
        vorher["tracks"][0]["content"]["instrument"]["parameters"] = json!({"slice.mode":0,
            "sampleAusschnitt":{"vonS":2,"dauerS":1.5},"schnipsel":[0.0,0.25,0.5]});
        let mut live = live();
        live["tracks"][0]["content"]["instrument"]["name"] = json!("slicepoly");
        live["tracks"][0]["content"]["instrument"]["sampleSourceId"] = Value::Null;
        live["tracks"][0]["content"]["instrument"]["parameters"] =
            json!({"slice.mode":1,"abfall":0.2,"presetId":null});
        let nachher = klang_uebernehmen(&vorher, &live, None).unwrap();
        let instrument = &nachher["tracks"][0]["content"]["instrument"];
        assert_eq!(instrument["sampleSourceId"], "sample");
        assert_eq!(
            instrument["parameters"],
            json!({"slice.mode":1,"sampleAusschnitt":{"vonS":2,"dauerS":1.5},
                "schnipsel":[0.0,0.25,0.5]})
        );
        // Kontrolle: Eine gewöhnliche Samplestimme folgt dem Spiegel weiter.
        live["tracks"][0]["content"]["instrument"]["name"] = json!("bass");
        let ohne = klang_uebernehmen(&projekt(), &live, None).unwrap();
        let instrument = &ohne["tracks"][0]["content"]["instrument"];
        assert_eq!(instrument["sampleSourceId"], Value::Null);
        assert!(instrument["parameters"].get("sampleAusschnitt").is_none());
    }

    #[test]
    fn klangmerge_laesst_geraetespuren_ihrem_geraet() {
        let mut vorher = projekt();
        vorher["extensions"]["beatgeraete"] =
            json!({"liste":[{"id":"g1","rollen":[{"rolle":"bass","spur":"t1"},{"rolle":"leer"}]}]});
        let mut live = live();
        live["tracks"][0]["enabled"] = json!(false);
        live["tracks"][0]["channel"]["eq"] = json!({"low":0.2});
        let nachher = klang_uebernehmen(&vorher, &live, None).unwrap();
        let (spur, alt) = (&nachher["tracks"][0], &vorher["tracks"][0]);
        assert_eq!(spur["content"], alt["content"]);
        assert_eq!(spur["enabled"], true);
        assert_eq!(spur["channel"]["gainDb"], -9);
        assert_eq!(spur["channel"]["eq"]["low"], 0.2);
        assert_eq!(spur["channel"]["effectSend"], 0.2);
        assert_eq!(spur["channel"]["filter"]["position"], -0.4);
        assert_eq!(spur["channel"]["filter"]["eigenerFilter"], 7);
        // Kontrolle: Ohne das Gerät nimmt dieselbe Spur Klang und Pegel des Spiegels.
        let ohne = klang_uebernehmen(&projekt(), &live, None).unwrap();
        assert_eq!(ohne["tracks"][0]["content"]["instrument"]["name"], "bass");
        assert_eq!(ohne["tracks"][0]["channel"]["gainDb"], -15);
    }

    #[test]
    fn klangherkunft_nennt_fremdes_und_herrenloses() {
        let mit = |h: Value| json!({"klangHerkunft": h});
        assert!(klang_fremd(&mit(json!({"projekt":"Set","editRevision":3})), "Set").is_none());
        assert!(
            klang_fremd(&json!({}), "Set").is_none(),
            "ältere Engine ohne das Feld"
        );
        let fremd = klang_fremd(&mit(json!({"projekt":"Anderes","editRevision":3})), "Set");
        assert!(fremd.unwrap().contains("Anderes"));
        assert!(
            klang_fremd(&mit(Value::Null), "Set")
                .unwrap()
                .contains("noch keinen Klang")
        );
    }

    #[test]
    fn klangmerge_geraetetafel_ist_die_des_katalogvertrags() {
        let text = include_str!("../../../../proben/geraete/katalog.json")
            .trim_start_matches(|c: char| c as u32 == 0xFEFF);
        let vertrag: Value = serde_json::from_str(text).unwrap();
        let mut erwartet: Vec<(String, Vec<String>)> = vertrag["klangarten"]
            .as_array()
            .unwrap()
            .iter()
            .map(|k| {
                let mut ids: Vec<String> = k["parameter"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .map(|e| e["id"].as_str().unwrap().to_string())
                    .collect();
                ids.sort();
                (k["name"].as_str().unwrap().to_string(), ids)
            })
            .collect();
        let mut tafel: Vec<(String, Vec<String>)> = GERAETE_REGLER
            .iter()
            .map(|(art, ids)| {
                let mut ids: Vec<String> = ids.iter().map(|s| s.to_string()).collect();
                ids.sort();
                (art.to_string(), ids)
            })
            .collect();
        erwartet.sort();
        tafel.sort();
        assert_eq!(tafel, erwartet);
    }
}
