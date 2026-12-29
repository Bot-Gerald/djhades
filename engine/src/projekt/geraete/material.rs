//! Die Aufnahme eines Geräts im Projekt: die Tat `geraetMaterial` für Kokytos.
//!
//! Die Aufnahme steht an der Spur wie bei jeder Samplespur: `instrument.sampleSourceId` nennt die Quelle,
//! `parameters.sampleAusschnitt` das Fenster darin; fehlt es, gilt die ganze Datei. Dazu kommt ein Feld:
//! `parameters.schnipsel`, die Anfänge der Schnipsel in Frames der Quelle, gezählt ab dem Anfang des Fensters. Fehlt es,
//! ist die Aufnahme ein einziger Schnipsel. Beide Felder sind keine Regler der Tafel: Presets, Fahrten und der Klang je
//! Muster lassen sie liegen.

use serde_json::{Map, Value, json};

use super::{
    Absage, Ergebnis, bekannte_art, geraet_index, geraete_oder_absage, instrument_mut, rollenspur,
    text,
};
use crate::audio::geraete::kokytos_gut::{SCHNIPSEL_MAX, geordnet};
use crate::audio::geraete::{KlangTafel, WIEDERGABE, kokytos::Kokytos, werte_aus_parametern};
use crate::audio::{Klangart, SampleAusschnitt, Stimme};
use crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX;
use crate::projekt::{
    AutomationLane, Instrument, ObjectId, Project, Source, SourceFormat, SourceOrigin, Track,
    TrackContent,
};
use crate::schnitt::Kurve;

pub const TAT: &str = "geraetMaterial";
/// Das Fenster der Aufnahme, dasselbe Feld wie bei jeder Samplespur.
pub const AUSSCHNITT: &str = "sampleAusschnitt";
/// Die Anfänge der Schnipsel.
pub const SCHNIPSEL: &str = "schnipsel";
/// Gleiche Teile und gefundene Einsätze beginnen so viele Sekunden vor ihrem Schlag: Der Schnipsel davor blendet gut eine
/// Millisekunde über seine Grenze hinaus aus, und der nächste Schlag soll darin nicht anklingen.
const VORLAUF_S: f64 = 0.0015;
/// Ein Einsatz so dicht am Anfang des Fensters (Sekunden) gehört dem ersten Schnipsel. Sonst läge auf der ersten Taste nur
/// die kurze Stille, mit der fast jede Aufnahme beginnt.
const ANFANG_S: f64 = 0.03;
/// Das längste Fenster in Frames: die Grenze jedes Sequenzer-Clips, als Stereo gerechnet (32 s bei 48 kHz).
const FENSTER_MAX: u64 = (SEQUENZER_CLIP_PCM_BYTES_MAX / (2 * size_of::<f32>())) as u64;

/// Was eine Spur liest: Datei, Fenster und Grenzen.
#[derive(Debug, Clone, PartialEq)]
pub struct Aufnahme {
    pub ort: String,
    pub ausschnitt: Option<SampleAusschnitt>,
    pub grenzen: Vec<u32>,
}

/// Ob der Klang dieses Instruments eine Aufnahme liest.
pub fn liest_material(instrument: &Instrument) -> bool {
    matches!(Klangart::von_name(&instrument.name), Some(Klangart::Geraet(g)) if g.liest_material())
}

/// Die Schnipselgrenzen eines Instruments; ohne Feld oder mit einem unlesbaren ist die Aufnahme ein Schnipsel.
pub fn grenzen(instrument: &Instrument) -> Vec<u32> {
    instrument
        .parameters
        .get(SCHNIPSEL)
        .and_then(liste)
        .unwrap_or_default()
}

/// Die Aufnahme einer Spur; `None`, wenn ihr Klang keine liest oder keine geladen ist.
pub fn aufnahme_der_spur(quellen: &[Source], track: &Track) -> Option<Aufnahme> {
    let TrackContent::Instrument { instrument } = &track.content else {
        return None;
    };
    if !liest_material(instrument) {
        return None;
    }
    let id = instrument.sample_source_id.as_ref()?;
    let quelle = quellen.iter().find(|s| &s.id == id)?;
    (!quelle.location.is_empty()).then(|| Aufnahme {
        ort: quelle.location.clone(),
        ausschnitt: fenster_der_spur(instrument),
        grenzen: grenzen(instrument),
    })
}

/// Ob eine Spur die zerlegte Stimme ihrer Aufnahme braucht: Die Wiedergabe „Stimme“ steht im Grundklang, im Klang eines
/// Musters oder auf einer Fahrt. Zerlegen kostet Rechenzeit und Speicher; darum nur dann.
pub fn braucht_stimme(
    track: &Track,
    tafel: Option<(&KlangTafel, Stimme)>,
    bahnen: &[AutomationLane],
) -> bool {
    let TrackContent::Instrument { instrument } = &track.content else {
        return false;
    };
    let Some(Klangart::Geraet(g)) = Klangart::von_name(&instrument.name) else {
        return false;
    };
    if !g.liest_material() {
        return false;
    }
    werte_aus_parametern(g, &instrument.parameters).is_ok_and(|w| Kokytos::braucht_stimme(&w))
        || tafel.is_some_and(|(tafel, stimme)| {
            tafel
                .plaetze
                .iter()
                .flat_map(|p| p.gueltige())
                .any(|e| e.stimme == stimme && e.art == g && Kokytos::braucht_stimme(&e.werte))
        })
        || bahnen
            .iter()
            .any(|b| b.enabled && b.target_id == track.id && b.parameter == WIEDERGABE)
}

fn fenster_der_spur(instrument: &Instrument) -> Option<SampleAusschnitt> {
    instrument
        .parameters
        .get(AUSSCHNITT)
        .filter(|v| !v.is_null())
        .and_then(|v| serde_json::from_value(v.clone()).ok())
}

/// Ob ein Wert als Schnipselliste taugt: höchstens [`SCHNIPSEL_MAX`] Framezahlen.
pub fn liste(wert: &Value) -> Option<Vec<u32>> {
    let liste = wert.as_array().filter(|l| l.len() <= SCHNIPSEL_MAX)?;
    liste
        .iter()
        .map(|g| g.as_u64().and_then(|g| u32::try_from(g).ok()))
        .collect()
}

fn form(satz: &str) -> Absage {
    Absage::Form(format!("{TAT}: {satz}"))
}

/// Die Tat. Prüfung des Dokuments und Revision übernimmt der Aufrufer (`geraete::tat_auf`).
pub fn setzen(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    if wunsch.get("muster").is_some_and(|m| !m.is_null()) {
        return Err(Absage::Nicht(
            "Die Aufnahme gilt für alle Muster; für eine zweite nimm ein zweites Gerät.".into(),
        ));
    }
    let id = text(wunsch, "geraet", TAT)?;
    let geraete = geraete_oder_absage(p)?;
    let g = &geraete.liste[geraet_index(&geraete, id)?];
    let art = bekannte_art(g)?;
    let rolle = art
        .def()
        .rollen
        .iter()
        .find(|r| r.stimme.liest_material())
        .ok_or_else(|| {
            Absage::Nicht(format!("{} spielt keine Aufnahme.", art.def().anzeigename))
        })?;
    let (index, _) = rollenspur(p, g, art, rolle.rolle)?;
    let name = g.name.clone();

    let quelle = wunsch.get("quelle");
    let fenster = wunsch.get("ausschnitt");
    let neue_grenzen = wunsch.get(SCHNIPSEL).filter(|v| !v.is_null());
    let teile = wunsch.get("teile").filter(|v| !v.is_null());
    let einsaetze = wunsch.get("einsaetze").filter(|v| !v.is_null());
    let schnitte = [neue_grenzen, teile, einsaetze].iter().flatten().count();
    if quelle.is_none() && fenster.is_none() && schnitte == 0 {
        return Err(form(
            "braucht quelle, ausschnitt, schnipsel, teile oder einsaetze",
        ));
    }
    if schnitte > 1 {
        return Err(form("nimmt nur eines von schnipsel, teile und einsaetze"));
    }
    let kein_instrument = || Absage::Nicht("Die Spur ist keine Instrumentspur.".into());

    if quelle.is_some_and(Value::is_null) {
        let i = instrument_mut(&mut p.tracks[index]).ok_or_else(kein_instrument)?;
        i.sample_source_id = None;
        i.parameters.remove(AUSSCHNITT);
        i.parameters.remove(SCHNIPSEL);
        return Ok(ergebnis(
            p,
            index,
            format!("{name}: Aufnahme herausgenommen"),
            &[],
        ));
    }

    let (altes_fenster, alte_grenzen, alte_quelle) = {
        let i = instrument_mut(&mut p.tracks[index]).ok_or_else(kein_instrument)?;
        (fenster_der_spur(i), grenzen(i), i.sample_source_id.clone())
    };
    let quelle_id = match quelle {
        Some(q) => quelle_anlegen(p, id, q)?,
        None => alte_quelle
            .clone()
            .ok_or_else(|| Absage::Nicht(format!("{name} hat noch keine Aufnahme.")))?,
    };
    let (rate, frames, quellname) = p
        .sources
        .iter()
        .find(|s| s.id == quelle_id)
        .and_then(|s| {
            let f = s.format.as_ref()?;
            Some((f.sample_rate, f.frames?, s.name.clone()))
        })
        .ok_or_else(|| {
            Absage::Nicht("Rate und Länge der Aufnahme sind unbekannt; lade sie neu.".into())
        })?;
    let mut hinweise = Vec::new();

    let fenster = match fenster {
        Some(Value::Object(o)) => Some(fenster_lesen(o, rate, frames, &mut hinweise)?),
        Some(Value::Null) => None,
        Some(_) => return Err(form("ausschnitt ist ein Objekt {anfang, laenge}")),
        None if quelle.is_some() => None,
        None => altes_fenster,
    };
    let fenster = if fenster.is_none() && frames > FENSTER_MAX {
        hinweise.push(format!(
            "Die Aufnahme ist länger als {} s; geladen ist ihr Anfang. Verschiebe das Fenster.",
            FENSTER_MAX / u64::from(rate).max(1)
        ));
        Some(fenster_neu(rate, 0, FENSTER_MAX))
    } else {
        fenster
    };
    let laenge = fenster.map_or(frames, |f| f.laenge);
    let ab = fenster.map_or(0, |f| f.anfang);

    let roh = if let Some(wert) = neue_grenzen {
        liste(wert).ok_or_else(|| {
            form(&format!(
                "schnipsel ist eine Liste von höchstens {SCHNIPSEL_MAX} Framezahlen"
            ))
        })?
    } else if let Some(wert) = teile {
        gleiche_teile(wert, laenge, rate)?
    } else if let Some(wert) = einsaetze {
        aus_einsaetzen(wert, ab, laenge, rate)?
    } else if quelle.is_some() && alte_quelle.as_ref() != Some(&quelle_id) {
        Vec::new()
    } else {
        // Das Fenster ist gewandert: Jede Grenze bleibt an ihrer Stelle der Aufnahme. Die erste ist der Fensteranfang.
        let alt = altes_fenster.map_or(0, |f| f.anfang);
        alte_grenzen
            .iter()
            .skip(1)
            .filter_map(|g| (alt + u64::from(*g)).checked_sub(ab))
            .filter_map(|g| u32::try_from(g).ok())
            .collect()
    };
    let laenge_u32 =
        u32::try_from(laenge).map_err(|_| Absage::Nicht("Die Aufnahme ist zu lang.".into()))?;
    let schnipsel = geordnet(&roh, laenge_u32, f64::from(rate));
    let verloren = roh
        .iter()
        .filter(|g| **g != 0)
        .count()
        .saturating_sub(schnipsel.len() - 1);
    if verloren > 0 && schnitte > 0 {
        hinweise.push(format!(
            "{verloren} Grenzen lagen zu eng oder außerhalb und fielen weg."
        ));
    }

    let i = instrument_mut(&mut p.tracks[index]).ok_or_else(kein_instrument)?;
    i.sample_source_id = Some(quelle_id);
    match fenster {
        Some(f) => {
            let wert = serde_json::to_value(f)
                .map_err(|e| Absage::Nicht(format!("Das Fenster ist nicht darstellbar: {e}")))?;
            i.parameters.insert(AUSSCHNITT.into(), wert);
        }
        None => {
            i.parameters.remove(AUSSCHNITT);
        }
    }
    if schnipsel.len() > 1 {
        i.parameters.insert(SCHNIPSEL.into(), json!(schnipsel));
    } else {
        i.parameters.remove(SCHNIPSEL);
    }
    let wort = if schnipsel.len() == 1 {
        "ein Schnipsel".to_string()
    } else {
        format!("{} Schnipsel", schnipsel.len())
    };
    let satz = if quelle.is_some() {
        format!("{name}: Aufnahme „{quellname}“, {wort}")
    } else {
        format!("{name}: {wort}")
    };
    Ok(ergebnis(p, index, satz, &hinweise))
}

/// Was die Quittung über die Aufnahme sagt: `material` (oder `null`) und `hinweise`.
fn ergebnis(p: &Project, index: usize, satz: String, hinweise: &[String]) -> Ergebnis {
    let mut felder = Map::new();
    felder.insert("spur".into(), json!(p.tracks[index].id));
    felder.insert("material".into(), bild(p, &p.tracks[index]));
    felder.insert("hinweise".into(), json!(hinweise));
    Ergebnis { satz, felder }
}

/// Die Aufnahme einer Spur, wie sie Oberfläche und Adapter zeigen.
pub fn bild(p: &Project, track: &Track) -> Value {
    let TrackContent::Instrument { instrument } = &track.content else {
        return Value::Null;
    };
    let Some(quelle) = instrument
        .sample_source_id
        .as_ref()
        .and_then(|id| p.sources.iter().find(|s| &s.id == id))
    else {
        return Value::Null;
    };
    let format = quelle.format.as_ref();
    json!({
        "quelle": {
            "id": quelle.id,
            "name": quelle.name,
            "pfad": quelle.location,
            "rate": format.map(|f| f.sample_rate),
            "kanaele": format.map(|f| f.channels),
            "frames": format.and_then(|f| f.frames),
        },
        "ausschnitt": fenster_der_spur(instrument),
        "schnipsel": instrument.parameters.get(SCHNIPSEL).cloned().unwrap_or(json!([0])),
    })
}

fn fenster_neu(abtastrate: u32, anfang: u64, laenge: u64) -> SampleAusschnitt {
    SampleAusschnitt {
        abtastrate,
        anfang,
        laenge,
        einblend_frames: 0,
        ausblend_frames: 0,
        einblend_kurve: Kurve::Linear,
        ausblend_kurve: Kurve::Linear,
    }
}

/// `{anfang, laenge}` in Frames der Quelle; was über die Datei oder die Grenze hinausragt, wird gekürzt.
fn fenster_lesen(
    o: &Map<String, Value>,
    rate: u32,
    frames: u64,
    hinweise: &mut Vec<String>,
) -> Result<SampleAusschnitt, Absage> {
    let zahl = |feld: &str| o.get(feld).and_then(Value::as_u64);
    if zahl("abtastrate").is_some_and(|r| r != u64::from(rate)) {
        return Err(Absage::Nicht(
            "Der Ausschnitt ist in einer anderen Abtastrate gezählt als die Aufnahme.".into(),
        ));
    }
    let anfang = zahl("anfang").unwrap_or(0);
    let wunsch = zahl("laenge").unwrap_or(frames.saturating_sub(anfang));
    if anfang >= frames || wunsch == 0 {
        return Err(Absage::Nicht(
            "Der Ausschnitt liegt außerhalb der Aufnahme.".into(),
        ));
    }
    let laenge = wunsch.min(frames - anfang).min(FENSTER_MAX);
    if laenge == FENSTER_MAX && wunsch > FENSTER_MAX {
        hinweise.push(format!(
            "Der Ausschnitt ist auf {} s gekürzt.",
            FENSTER_MAX / u64::from(rate).max(1)
        ));
    }
    Ok(fenster_neu(rate, anfang, laenge))
}

/// `teile` gleiche Stücke; jedes außer dem ersten beginnt [`VORLAUF_S`] vor seinem Schlag.
fn gleiche_teile(wert: &Value, laenge: u64, rate: u32) -> Result<Vec<u32>, Absage> {
    let teile = wert
        .as_u64()
        .filter(|n| (1..=SCHNIPSEL_MAX as u64).contains(n))
        .ok_or_else(|| {
            Absage::Nicht(format!(
                "teile ist eine ganze Zahl von 1 bis {SCHNIPSEL_MAX}."
            ))
        })?;
    let vorlauf = VORLAUF_S * f64::from(rate);
    Ok((0..teile)
        .map(|i| {
            let schlag = laenge as f64 * i as f64 / teile as f64;
            (schlag - vorlauf).round().max(0.0) as u32
        })
        .collect())
}

/// Was außerhalb liegt, gehört nicht zu diesem Fenster und fällt ohne Satz weg, ebenso ein Einsatz gleich am Anfang
/// ([`ANFANG_S`]).
fn aus_einsaetzen(wert: &Value, ab: u64, laenge: u64, rate: u32) -> Result<Vec<u32>, Absage> {
    let liste = wert
        .as_array()
        .and_then(|l| {
            l.iter()
                .map(|s| s.as_f64().filter(|s| s.is_finite()))
                .collect::<Option<Vec<f64>>>()
        })
        .ok_or_else(|| form("einsaetze ist eine Liste von Sekunden"))?;
    Ok(liste
        .into_iter()
        .map(|s| ((s - VORLAUF_S) * f64::from(rate)).round() - ab as f64)
        .filter(|g| *g >= ANFANG_S * f64::from(rate) && *g < laenge as f64)
        .map(|g| g as u32)
        .collect())
}

/// Die Quelle zu einem Pfad: eine vorhandene mit demselben Ort oder eine neue.
fn quelle_anlegen(p: &mut Project, geraet: &str, q: &Value) -> Result<ObjectId, Absage> {
    let pfad = q
        .get("pfad")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| form("quelle braucht einen pfad"))?;
    let zahl = |feld: &str| q.get(feld).and_then(Value::as_u64).filter(|n| *n > 0);
    let format = match (
        zahl("rate").and_then(|r| u32::try_from(r).ok()),
        zahl("kanaele").and_then(|k| u16::try_from(k).ok()),
        zahl("frames"),
    ) {
        (Some(sample_rate), Some(channels), Some(frames)) => SourceFormat {
            sample_rate,
            channels,
            frames: Some(frames),
        },
        _ => {
            return Err(Absage::Nicht(
                "Rate, Kanäle und Länge der Aufnahme fehlen.".into(),
            ));
        }
    };
    let ort = |s: &str| s.replace('\\', "/");
    if let Some(s) = p.sources.iter_mut().find(|s| ort(&s.location) == ort(pfad)) {
        // Der Kopf der Datei ist eben gemessen: Eine ersetzte Datei nennt ab jetzt ihre neue Länge.
        if s.format.is_none() || matches!(s.origin, SourceOrigin::Imported) {
            s.format = Some(format);
        }
        return Ok(s.id.clone());
    }
    let mut nummer = 1u32;
    let id = loop {
        let id = ObjectId(format!("{geraet}:aufnahme:{nummer}"));
        if !p.sources.iter().any(|s| s.id == id) {
            break id;
        }
        nummer += 1;
    };
    let name = q
        .get("name")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .or_else(|| pfad.rsplit(['/', '\\']).next())
        .unwrap_or(pfad);
    p.sources.push(Source {
        id: id.clone(),
        name: name.into(),
        location: pfad.into(),
        previous_locations: vec![],
        format: Some(format),
        fingerprint: None,
        beatgrid: None,
        origin: SourceOrigin::Imported,
    });
    Ok(id)
}

#[cfg(test)]
#[path = "material_tests.rs"]
mod tests;
