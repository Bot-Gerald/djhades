//! Die Gerätespuren bleiben geteilt; jedes Muster des globalen Sequenzers darf einen eigenen,
//! vollständigen Satz Geräteregler und Pegel tragen. Er steht unter `extensions.musterKlang`
//! (Schema bleibt 3; ein älterer Stand behält den Teilbaum als Unbekanntes):
//!
//! ```json
//! "musterKlang": { "version": 1, "muster": { "<musterId>": { "geraete": { "<geraetId>": {
//!   "preset": { "quelle": "werk", "kennung": "…", "geaendert": true },
//!   "spuren": { "<spurId>": { "werte": { "filter.baseHz": 420.0 }, "pegelDb": -7.5 } } } } } } }
//! ```
//!
//! Was gilt: Für eine Gerätespur in einem Muster der Grundklang (`instrument.parameters`,
//! `channel.gainDb`), darüber die Werte und der Pegel ihres Eintrags. Ein Wert, den die Tafel
//! der Gerätestimme nicht kennt, bleibt im Dokument und wirkt nicht; Saat und Geräteart kommen
//! immer aus der Spur. Ein Eintrag für ein gelöschtes Muster oder eine gelöschte Spur bleibt
//! stehen und wirkt nicht (die Oberfläche kennt den Teilbaum nicht und soll Muster löschen
//! können, ohne an der Validierung zu scheitern).

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use super::{
    Absage, Beatgeraete, EIGENES_PRESET, Ergebnis, Geraet, Presetherkunft, bekannte_art,
    eigener_pegel, eigener_wert, geraet_index, geraete_oder_absage, pegel_begrenzen, presetpegel,
    presetwert, rollenspur, rollenspur_oder_verwaist, text, wert_begrenzen, zahl,
};
use crate::audio::Stimme;
use crate::audio::geraete::{
    self as katalog, GERAET_PARAM_MAX, GeraeteArt, GeraeteStimme, KlangEintrag, KlangPlatz,
    KlangTafel,
};
use crate::projekt::{ObjectId, Project, Track, TrackContent};

/// Der Schlüssel unter `extensions`.
pub const SCHLUESSEL: &str = "musterKlang";
/// Die Fassung des Teilbaums, die diese Engine schreibt.
pub const FASSUNG: u32 = 1;
/// So viele Musterplätze trägt eine Tafel höchstens: Das Planereignis nennt den Platz als `u8`.
pub const PLAETZE_MAX: usize = 256;

/// Der Teilbaum `extensions.musterKlang`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MusterKlang {
    pub version: u32,
    #[serde(default)]
    pub muster: BTreeMap<String, Musterklang>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Der eigene Klang eines Musters: je Gerät ein Satz.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Musterklang {
    #[serde(default)]
    pub geraete: BTreeMap<String, Geraetsatz>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Der Satz eines Geräts in einem Muster: Herkunft des Presets und je Spur Werte und Pegel.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Geraetsatz {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Presetherkunft>,
    #[serde(default)]
    pub spuren: BTreeMap<String, Spursatz>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Werte und Pegel einer Gerätespur in einem Muster.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Spursatz {
    /// `{kennung: wert}` — beim Einschalten der volle Satz der Tafel.
    #[serde(default)]
    pub werte: Map<String, Value>,
    #[serde(default, rename = "pegelDb", skip_serializing_if = "Option::is_none")]
    pub pegel_db: Option<f64>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Liest den Teilbaum. `None`, wenn das Projekt keinen trägt.
pub fn lesen(p: &Project) -> Result<Option<MusterKlang>, String> {
    match p.extensions.get(SCHLUESSEL) {
        None => Ok(None),
        Some(wert) => serde_json::from_value(wert.clone())
            .map(Some)
            .map_err(|e| format!("Der Klang je Muster des Projekts ist nicht lesbar: {e}")),
    }
}

/// Was ein Regler in den eigenen Klängen aller Muster gilt. Ohne Abschrift des Teilbaums: Danach fragt jedes
/// Sichern.
pub(crate) fn werte_von<'a>(p: &'a Project, kennung: &'a str) -> impl Iterator<Item = f64> + 'a {
    fn kinder<'a>(v: &'a Value, feld: &'static str) -> impl Iterator<Item = &'a Value> {
        v.get(feld)
            .and_then(Value::as_object)
            .into_iter()
            .flat_map(|o| o.values())
    }
    p.extensions
        .get(SCHLUESSEL)
        .into_iter()
        .flat_map(|klang| kinder(klang, "muster"))
        .flat_map(|muster| kinder(muster, "geraete"))
        .flat_map(|geraet| kinder(geraet, "spuren"))
        .filter_map(move |spur| spur.get("werte")?.get(kennung)?.as_f64())
}

/// Schreibt den Teilbaum zurück. Ohne Muster und ohne Fremdes verschwindet er ganz.
fn schreiben(p: &mut Project, mk: &MusterKlang) -> Result<(), Absage> {
    if mk.muster.is_empty() && mk.rest.is_empty() {
        p.extensions.remove(SCHLUESSEL);
        return Ok(());
    }
    let wert = serde_json::to_value(mk)
        .map_err(|e| Absage::Nicht(format!("Der Klang je Muster ist nicht darstellbar: {e}")))?;
    p.extensions.insert(SCHLUESSEL.into(), wert);
    Ok(())
}

/// Ob der Plan Klang-Ereignisse und eine Tafel braucht: Der Teilbaum trägt mindestens ein Muster.
pub fn aktiv(p: &Project) -> bool {
    matches!(lesen(p), Ok(Some(mk)) if !mk.muster.is_empty())
}

/// Die Musterliste, deren Index der Platz eines Klang-Ereignisses ist — nur für den globalen
/// Sequenzer (`owner`) und nur, wenn das Projekt einen eigenen Klang je Muster trägt.
pub(crate) fn klangplaetze<'a>(p: &'a Project, owner: &ObjectId) -> Option<&'a [ObjectId]> {
    let global = p.global_sequencer.as_ref()?;
    if &global.id != owner || !aktiv(p) {
        return None;
    }
    Some(&global.state.pattern_ids)
}

/// Der Platz eines Musters in `plaetze`, wenn er in ein `u8` passt.
pub(crate) fn platz_von(plaetze: &[ObjectId], muster: &ObjectId) -> Option<u8> {
    plaetze
        .iter()
        .position(|id| id == muster)
        .and_then(|i| u8::try_from(i).ok())
}

// ── Validierung ──────────────────────────────────────────────────────────

/// Eine Kennung, die die Tafel nicht kennt, und ein Eintrag für ein fehlendes Muster, Gerät
/// oder eine fehlende Spur bleiben gültig und wirken nicht.
pub(crate) fn pruefen(p: &Project) -> Result<(), String> {
    let Some(mk) = lesen(p)? else {
        return Ok(());
    };
    for (muster, klang) in &mk.muster {
        for (geraet, satz) in &klang.geraete {
            for (spur, eintrag) in &satz.spuren {
                let track = p.tracks.iter().find(|t| t.id.0 == *spur);
                for (kennung, wert) in &eintrag.werte {
                    let Some(zahl) = wert.as_f64().filter(|z| z.is_finite()) else {
                        return Err(format!(
                            "Klang je Muster {muster}/{geraet}/{spur}: {kennung} ist keine endliche Zahl"
                        ));
                    };
                    if let Some((min, max)) =
                        track.and_then(|t| crate::projekt::planung::geraetebereich(t, kennung))
                        && !(min..=max).contains(&zahl)
                    {
                        return Err(format!(
                            "Klang je Muster {muster}/{geraet}/{spur}: {kennung} liegt ausserhalb {min} bis {max}"
                        ));
                    }
                }
                if let Some(db) = eintrag.pegel_db
                    && !(db.is_finite() && (PEGEL_MIN_DB..=PEGEL_MAX_DB).contains(&db))
                {
                    return Err(format!(
                        "Klang je Muster {muster}/{geraet}/{spur}: pegelDb liegt ausserhalb {PEGEL_MIN_DB} bis {PEGEL_MAX_DB} dB"
                    ));
                }
            }
        }
    }
    Ok(())
}

const PEGEL_MIN_DB: f64 = -60.0;
const PEGEL_MAX_DB: f64 = 0.0;

// ── Der wirksame Klang und die Tafel ─────────────────────────────────────

/// Der wirksame Klang einer Gerätespur in einem Muster.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Spurwerte {
    /// Der Platz der Spur in der übergebenen Spurfolge (= Stimme).
    pub stimme: usize,
    pub art: GeraeteStimme,
    pub werte: [f32; GERAET_PARAM_MAX],
    pub pegel_db: f64,
}

/// Der Eintrag einer Spur in einem Muster, wenn es einen gibt.
fn eintrag<'a>(
    mk: &'a MusterKlang,
    muster: &ObjectId,
    geraet: &str,
    spur: &ObjectId,
) -> Option<&'a Spursatz> {
    mk.muster
        .get(&muster.0)?
        .geraete
        .get(geraet)?
        .spuren
        .get(&spur.0)
}

/// Je Musterplatz (`patternIds` des globalen Sequenzers, höchstens [`PLAETZE_MAX`]) der wirksame
/// Klang jeder Gerätespur aus `spuren` — `spuren` ist die Stimmenfolge des Wegs (live die
/// Besitzerspuren, im Render die Spuren des Plans). `None`, wenn das Projekt keinen eigenen Klang
/// je Muster trägt.
pub(crate) fn plaetze(
    p: &Project,
    spuren: &[&Track],
) -> Result<Option<Vec<Vec<Spurwerte>>>, String> {
    let Some(mk) = lesen(p)?.filter(|mk| !mk.muster.is_empty()) else {
        return Ok(None);
    };
    let Some(global) = p.global_sequencer.as_ref() else {
        return Ok(None);
    };
    let geraete = super::lesen(p)?;
    // Der Grundklang je Spur einmal: Gerät, Geräteart, Werte, Pegel.
    let mut grund = Vec::new();
    for (stimme, track) in spuren.iter().enumerate().take(crate::audio::MAX_STIMMEN) {
        let bereinigt = crate::projekt::klangvertrag::geraetespur_bereinigt(track);
        let Ok(Some(k)) = super::spurklang(geraete.as_ref(), &bereinigt) else {
            continue;
        };
        grund.push((stimme, *track, k));
    }
    let mut alle = Vec::new();
    for muster in global.state.pattern_ids.iter().take(PLAETZE_MAX) {
        let mut platz = Vec::with_capacity(grund.len());
        for (stimme, track, k) in &grund {
            let mut werte = k.werte;
            let mut pegel_db = track.channel.gain_db;
            if let Some(e) = k
                .geraet
                .as_deref()
                .and_then(|g| eintrag(&mk, muster, g, &track.id))
            {
                for (kennung, wert) in &e.werte {
                    if let Some(zahl) = wert.as_f64()
                        && let Ok((index, gueltig, _)) = katalog::wert_pruefen(k.art, kennung, zahl)
                        && let Some(ziel) = werte.get_mut(usize::from(index))
                    {
                        *ziel = gueltig;
                    }
                }
                if let Some(db) = e.pegel_db.filter(|db| db.is_finite()) {
                    pegel_db = db.clamp(PEGEL_MIN_DB, PEGEL_MAX_DB);
                }
            }
            platz.push(Spurwerte {
                stimme: *stimme,
                art: k.art,
                werte,
                pegel_db,
            });
        }
        alle.push(platz);
    }
    Ok(Some(alle))
}

/// Der Pegelfaktor, Bit für Bit wie `Sequenzer::setze_geraet_satz` ihn aus `pegel_db` rechnet.
fn pegelfaktor(db: f64) -> f32 {
    10f32.powf((db as f32).clamp(-60.0, 12.0) / 20.0)
}

fn tafel_aus(plaetze: &[Vec<Spurwerte>], mit_pegel: bool) -> KlangTafel {
    let plaetze: Vec<KlangPlatz> = plaetze
        .iter()
        .map(|platz| {
            let mut satz = KlangPlatz::neu();
            for s in platz {
                satz.anhaengen(KlangEintrag {
                    stimme: Stimme::von_index(s.stimme),
                    art: s.art,
                    werte: s.werte,
                    pegel: mit_pegel.then(|| pegelfaktor(s.pegel_db)),
                });
            }
            satz
        })
        .collect();
    KlangTafel {
        plaetze: plaetze.into_boxed_slice(),
        sofort: false,
    }
}

/// Die Tafel des Live-Wegs: `spuren` sind die Besitzerspuren des globalen Sequenzers in ihrer
/// Stimmenfolge (`seq_klangladen::besitzerspuren`, aus dem bereinigten Projekt), der Pegel geht
/// als Faktor über den Stimmenkanal. `None` ohne eigenen Klang je Muster.
pub fn tafel_live(p: &Project, spuren: &[&Track]) -> Result<Option<KlangTafel>, String> {
    Ok(plaetze(p, spuren)?.map(|plaetze| tafel_aus(&plaetze, true)))
}

/// Klang je Muster im Offline-Zwilling.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct RenderKlang {
    pub tafel: KlangTafel,
    /// `[platz][stimme]`; `None` für eine Stimme ohne Gerätespur.
    pub pegel: Vec<Vec<Option<f32>>>,
}

/// Der [`RenderKlang`] für die Spuren eines Offline-Plans (nach Kennung sortiert, nur Spuren mit
/// Noten). Nie eine Live-Tafel an den Render geben: Die Stimmenfolgen der zwei Wege sind
/// verschieden.
pub(crate) fn render_klang(p: &Project, spuren: &[Track]) -> Result<Option<RenderKlang>, String> {
    let refs: Vec<&Track> = spuren.iter().collect();
    let Some(plaetze) = plaetze(p, &refs)? else {
        return Ok(None);
    };
    let pegel = plaetze
        .iter()
        .map(|platz| {
            let mut je_stimme = vec![None; spuren.len()];
            for s in platz {
                if let Some(ziel) = je_stimme.get_mut(s.stimme) {
                    *ziel = Some(crate::schnitt::db_zu_linear_bounce(s.pegel_db as f32));
                }
            }
            je_stimme
        })
        .collect();
    Ok(Some(RenderKlang {
        tafel: tafel_aus(&plaetze, false),
        pegel,
    }))
}

// ── Die Taten ────────────────────────────────────────────────────────────

/// Der Musterplatz einer Tat: Das Muster gehört dem globalen Sequenzer und liegt unter den ersten
/// [`PLAETZE_MAX`] seiner Muster.
fn muster_pruefen(p: &Project, muster: &str) -> Result<(), Absage> {
    let global = p
        .global_sequencer
        .as_ref()
        .ok_or_else(|| Absage::Nicht("Das Projekt hat keinen globalen Sequenzer.".into()))?;
    match global
        .state
        .pattern_ids
        .iter()
        .position(|id| id.0 == muster)
    {
        Some(i) if i < PLAETZE_MAX => Ok(()),
        Some(_) => Err(Absage::Nicht(format!(
            "Einen eigenen Klang tragen nur die ersten {PLAETZE_MAX} Muster des Sequenzers."
        ))),
        None => Err(Absage::Nicht(format!(
            "Das Muster {muster} gehört nicht zum globalen Sequenzer."
        ))),
    }
}

fn leer() -> MusterKlang {
    MusterKlang {
        version: FASSUNG,
        muster: BTreeMap::new(),
        rest: Map::new(),
    }
}

/// Der wirksame Satz eines Geräts in einem Muster, vollständig: alle Tafelwerte und Pegel
/// jeder Rollenspur — aus dem Eintrag des Musters, wo es einen gibt, sonst aus dem Grundklang.
/// Rollen ohne gültige Spur fehlen.
fn wirksamer_satz(
    p: &Project,
    mk: &MusterKlang,
    g: &Geraet,
    art: GeraeteArt,
    muster: Option<&str>,
) -> Geraetsatz {
    let quelle = muster
        .and_then(|m| mk.muster.get(m))
        .and_then(|k| k.geraete.get(&g.id));
    let mut satz = Geraetsatz {
        preset: quelle.map_or_else(|| g.preset.clone(), |q| q.preset.clone()),
        spuren: BTreeMap::new(),
        rest: Map::new(),
    };
    for platz in &g.rollen {
        let Ok((index, def)) = rollenspur(p, g, art, &platz.rolle) else {
            continue;
        };
        let track = &p.tracks[index];
        let TrackContent::Instrument { instrument } = &track.content else {
            continue;
        };
        let eigen = quelle.and_then(|q| q.spuren.get(&track.id.0));
        let mut werte = Map::new();
        for param in katalog::tafel(def.stimme) {
            let wert = eigen
                .and_then(|e| e.werte.get(param.kennung))
                .and_then(Value::as_f64)
                .or_else(|| {
                    instrument
                        .parameters
                        .get(param.kennung)
                        .and_then(Value::as_f64)
                })
                .unwrap_or(param.vorgabe);
            werte.insert(param.kennung.into(), json!(wert));
        }
        let pegel_db = eigen
            .and_then(|e| e.pegel_db)
            .unwrap_or(track.channel.gain_db);
        satz.spuren.insert(
            track.id.0.clone(),
            Spursatz {
                werte,
                pegel_db: Some(pegel_db),
                rest: Map::new(),
            },
        );
    }
    satz
}

/// Die Tat `musterKlang {muster, an | aus | von, geraet?}`: einen eigenen Klang für ein Muster
/// einschalten (Kopie des Grundklangs), herausnehmen (es gilt wieder der Grundklang) oder von
/// einem anderen Muster übernehmen (dessen wirksamer Klang). Ohne `geraet` für alle Geräte.
///
/// Rechnet nur auf dem Dokument; Prüfung und Revision übernimmt der Aufrufer (`geraete::tat` oder
/// die Projekttransaktion des MCP-Adapters).
pub fn tat_musterklang(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    const TAT: &str = "musterKlang";
    let muster = text(wunsch, "muster", TAT)?.to_string();
    muster_pruefen(p, &muster)?;
    let an = wunsch.get("an").and_then(Value::as_bool) == Some(true);
    let aus = wunsch.get("aus").and_then(Value::as_bool) == Some(true);
    let von = match wunsch.get("von") {
        None | Some(Value::Null) => None,
        Some(Value::String(s)) => Some(s.clone()),
        Some(_) => return Err(Absage::Form(format!("{TAT}: von ist eine Musterkennung"))),
    };
    if usize::from(an) + usize::from(aus) + usize::from(von.is_some()) != 1 {
        return Err(Absage::Form(format!(
            "{TAT} braucht genau eines von an: true, aus: true oder von: <muster>"
        )));
    }
    let geraete = geraete_oder_absage(p)?;
    let auswahl: Vec<&Geraet> = match wunsch.get("geraet") {
        None | Some(Value::Null) => geraete.liste.iter().collect(),
        Some(Value::String(id)) => vec![&geraete.liste[geraet_index(&geraete, id)?]],
        Some(_) => return Err(Absage::Form(format!("{TAT}: geraet ist eine Kennung"))),
    };
    let mut mk = lesen(p).map_err(Absage::Nicht)?.unwrap_or_else(leer);
    let mut betroffen: Vec<String> = Vec::new();
    if let Some(quelle) = &von {
        if quelle == &muster {
            return Err(Absage::Nicht(
                "Ein Muster übernimmt seinen Klang nicht von sich selbst.".into(),
            ));
        }
        muster_pruefen(p, quelle)?;
        for g in &auswahl {
            let Some(art) = katalog::art_von_name(&g.art) else {
                continue;
            };
            let satz = wirksamer_satz(p, &mk, g, art, Some(quelle.as_str()));
            mk.muster
                .entry(muster.clone())
                .or_default()
                .geraete
                .insert(g.id.clone(), satz);
            betroffen.push(g.name.clone());
        }
    } else if an {
        for g in &auswahl {
            let Some(art) = katalog::art_von_name(&g.art) else {
                continue;
            };
            let schon = mk
                .muster
                .get(&muster)
                .is_some_and(|k| k.geraete.contains_key(&g.id));
            if schon {
                continue;
            }
            let satz = wirksamer_satz(p, &mk, g, art, None);
            mk.muster
                .entry(muster.clone())
                .or_default()
                .geraete
                .insert(g.id.clone(), satz);
            betroffen.push(g.name.clone());
        }
    } else if let Some(klang) = mk.muster.get_mut(&muster) {
        for g in &auswahl {
            if klang.geraete.remove(&g.id).is_some() {
                betroffen.push(g.name.clone());
            }
        }
        if klang.geraete.is_empty() && klang.rest.is_empty() {
            mk.muster.remove(&muster);
        }
    }
    if betroffen.is_empty() {
        return Err(Absage::Nicht(if aus {
            "Dieses Muster hat keinen eigenen Klang.".into()
        } else if an {
            "Dieses Muster hat schon einen eigenen Klang.".into()
        } else {
            "Kein Gerät mit Spuren, dessen Klang sich übernehmen liesse.".into()
        }));
    }
    schreiben(p, &mk)?;
    let satz = if aus {
        format!("Muster: eigener Klang aus ({})", betroffen.join(", "))
    } else if an {
        format!("Muster: eigener Klang an ({})", betroffen.join(", "))
    } else {
        format!("Muster: Klang übernommen ({})", betroffen.join(", "))
    };
    let mut felder = Map::new();
    felder.insert("muster".into(), json!(muster));
    felder.insert("geraete".into(), json!(betroffen));
    Ok(Ergebnis { satz, felder })
}

/// Der eigene Klang des Musters `quelle` als Kopie auf das Muster `ziel` (Transaktion `musterKopieren
/// vollständig`): Das Ziel klingt danach wie die Quelle — mit einer Kopie ihres Eintrags, oder, wenn die Quelle
/// keinen hat, ohne eigenen Eintrag im Grundklang. Ohne Teilbaum und ohne Änderung bleibt das Dokument Byte für
/// Byte; ein leerer Teilbaum verschwindet wie bei der Tat.
pub(crate) fn klang_kopieren(p: &mut Project, quelle: &str, ziel: &str) -> Result<(), String> {
    let Some(mut mk) = lesen(p)? else {
        return Ok(());
    };
    let neu = mk.muster.get(quelle).cloned();
    if mk.muster.get(ziel) == neu.as_ref() {
        return Ok(());
    }
    match neu {
        Some(klang) => {
            mk.muster.insert(ziel.to_string(), klang);
        }
        None => {
            mk.muster.remove(ziel);
        }
    }
    schreiben(p, &mk).map_err(|a| a.satz().to_string())
}

/// Der Satz eines Geräts im Muster zum Schreiben: vorhanden, oder als Kopie des Grundklangs angelegt
/// (dann hat das Muster ab hier seinen eigenen Klang für dieses Gerät).
fn satz_im_muster<'a>(
    p: &Project,
    mk: &'a mut MusterKlang,
    g: &Geraet,
    art: GeraeteArt,
    muster: &str,
    neu_angelegt: &mut bool,
) -> &'a mut Geraetsatz {
    let fehlt = !mk
        .muster
        .get(muster)
        .is_some_and(|k| k.geraete.contains_key(&g.id));
    if fehlt {
        let satz = wirksamer_satz(p, mk, g, art, None);
        mk.muster
            .entry(muster.to_string())
            .or_default()
            .geraete
            .insert(g.id.clone(), satz);
        *neu_angelegt = true;
    }
    mk.muster
        .entry(muster.to_string())
        .or_default()
        .geraete
        .entry(g.id.clone())
        .or_default()
}

/// Ob der Satz eines Geräts im Muster noch genau sein Preset klingt (wie `weicht_ab` für den
/// Grundklang).
fn weicht_im_muster_ab(
    satz: &Geraetsatz,
    g: &Geraet,
    art: GeraeteArt,
    eigen: Option<&Value>,
) -> bool {
    let Some(herkunft) = &satz.preset else {
        return true;
    };
    let werk = match herkunft.quelle.as_str() {
        "werk" => match katalog::preset(art, &herkunft.kennung) {
            Some(preset) => Some(preset),
            None => return true,
        },
        "eigen" if eigen.is_some() => None,
        _ => return true,
    };
    for platz in &g.rollen {
        let Some(def) = art.def().rolle(&platz.rolle) else {
            continue;
        };
        let Some(spur) = satz.spuren.get(&platz.spur.0) else {
            continue;
        };
        for param in katalog::tafel(def.stimme) {
            let ist = spur
                .werte
                .get(param.kennung)
                .and_then(Value::as_f64)
                .unwrap_or(param.vorgabe);
            let soll = match (werk, eigen) {
                (Some(preset), _) => presetwert(preset, def.rolle, param),
                (None, Some(eigen)) => eigener_wert(eigen, def.rolle, param),
                (None, None) => return true,
            };
            if (ist - soll).abs() > 1e-9 {
                return true;
            }
        }
        let soll_pegel = match (werk, eigen) {
            (Some(preset), _) => Some(presetpegel(preset, def.rolle)),
            (None, Some(eigen)) => eigener_pegel(eigen, def.rolle),
            (None, None) => None,
        };
        if let (Some(soll), Some(ist)) = (soll_pegel, spur.pegel_db)
            && (ist - soll).abs() > 1e-9
        {
            return true;
        }
    }
    false
}

/// `geraetWerte` mit `muster`: schreibt Werte und Pegel in den Satz des Musters statt in den
/// Grundklang. Hat das Muster für dieses Gerät noch keinen eigenen Klang, wird er zuerst als Kopie
/// des Grundklangs angelegt. Die übrigen Muster und der Grundklang bleiben Byte für Byte.
pub(super) fn werte_im_muster(
    p: &mut Project,
    wunsch: &Value,
    muster: &str,
) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetWerte";
    muster_pruefen(p, muster)?;
    let id = text(wunsch, "geraet", TAT)?;
    let leer_map = Map::new();
    let werte = match wunsch.get("werte") {
        None | Some(Value::Null) => &leer_map,
        Some(Value::Object(w)) => w,
        Some(_) => {
            return Err(Absage::Form(format!(
                "{TAT}: werte ist ein Objekt {{rolle: {{kennung: wert}}}}"
            )));
        }
    };
    let pegel = match wunsch.get("pegelDb") {
        None | Some(Value::Null) => &leer_map,
        Some(Value::Object(w)) => w,
        Some(_) => {
            return Err(Absage::Form(format!(
                "{TAT}: pegelDb ist ein Objekt {{rolle: dB}}"
            )));
        }
    };
    if werte.is_empty() && pegel.is_empty() {
        return Err(Absage::Form(format!("{TAT} braucht werte oder pegelDb")));
    }
    let geraete: Beatgeraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let g = geraete.liste[gi].clone();
    let art = bekannte_art(&g)?;
    let mut mk = lesen(p).map_err(Absage::Nicht)?.unwrap_or_else(leer);
    let mut angelegt = false;

    let mut hinweise = Vec::new();
    let mut gesetzt: Map<String, Value> = Map::new();
    let mut gesetzt_pegel: Map<String, Value> = Map::new();
    let mut aenderungen: Vec<String> = Vec::new();
    let mut verwaist: Vec<String> = Vec::new();
    // Erst alles prüfen und rechnen, dann den Satz anfassen: Eine Absage lässt das Dokument stehen.
    let mut schreibe_werte: Vec<(String, String, f64, f64, String)> = Vec::new();
    for (rolle, eintraege) in werte {
        let Value::Object(eintraege) = eintraege else {
            return Err(Absage::Form(format!(
                "{TAT}: werte.{rolle} ist ein Objekt {{kennung: wert}}"
            )));
        };
        let Some((index, def)) = rollenspur_oder_verwaist(p, &g, art, rolle, &mut verwaist)? else {
            continue;
        };
        let spur = p.tracks[index].id.0.clone();
        let mut rollenwerte = Map::new();
        for (kennung, wert) in eintraege {
            let Some(zahl_roh) = wert.as_f64() else {
                return Err(Absage::Nicht(format!(
                    "Der Wert für „{kennung}“ von {} ist keine Zahl.",
                    def.anzeigename
                )));
            };
            let (gueltig, hinweis) =
                wert_begrenzen(def.stimme, kennung, zahl_roh).map_err(Absage::Nicht)?;
            hinweise.extend(hinweis.map(|h| format!("{}: {h}", def.anzeigename)));
            let param = katalog::tafel(def.stimme)
                .iter()
                .find(|q| q.kennung == kennung)
                .ok_or_else(|| Absage::Nicht(format!("Der Regler „{kennung}“ fehlt.")))?;
            schreibe_werte.push((
                spur.clone(),
                kennung.clone(),
                gueltig,
                param.vorgabe,
                format!("{}: {}", def.anzeigename, param.anzeige),
            ));
            rollenwerte.insert(kennung.clone(), json!(gueltig));
        }
        gesetzt.insert(rolle.clone(), Value::Object(rollenwerte));
    }
    let mut schreibe_pegel: Vec<(String, f64, String)> = Vec::new();
    for (rolle, db) in pegel {
        let Some((index, def)) = rollenspur_oder_verwaist(p, &g, art, rolle, &mut verwaist)? else {
            continue;
        };
        let Some(db) = db.as_f64() else {
            return Err(Absage::Nicht(format!(
                "Der Pegel von {} ist keine Zahl.",
                def.anzeigename
            )));
        };
        let (gueltig, hinweis) = pegel_begrenzen(def.anzeigename, db)?;
        hinweise.extend(hinweis);
        schreibe_pegel.push((
            p.tracks[index].id.0.clone(),
            gueltig,
            def.anzeigename.to_string(),
        ));
        gesetzt_pegel.insert(rolle.clone(), json!(gueltig));
    }
    if schreibe_werte.is_empty()
        && schreibe_pegel.is_empty()
        && let Some(erster) = verwaist.first()
    {
        return Err(Absage::Nicht(erster.clone()));
    }
    hinweise.extend(verwaist);

    let satz = satz_im_muster(p, &mut mk, &g, art, muster, &mut angelegt);
    for (spur, kennung, gueltig, vorgabe, anzeige) in schreibe_werte {
        let eintrag = satz.spuren.entry(spur).or_default();
        let alt = eintrag
            .werte
            .get(&kennung)
            .and_then(Value::as_f64)
            .unwrap_or(vorgabe);
        eintrag.werte.insert(kennung, json!(gueltig));
        aenderungen.push(format!("{anzeige} {} → {}", zahl(alt), zahl(gueltig)));
    }
    for (spur, gueltig, anzeige) in schreibe_pegel {
        let eintrag = satz.spuren.entry(spur).or_default();
        let alt = eintrag.pegel_db.unwrap_or(0.0);
        eintrag.pegel_db = Some(gueltig);
        aenderungen.push(format!(
            "{anzeige}: Pegel {} → {} dB",
            zahl(alt),
            zahl(gueltig)
        ));
    }
    let geaendert = weicht_im_muster_ab(satz, &g, art, wunsch.get(EIGENES_PRESET));
    if let Some(herkunft) = satz.preset.as_mut() {
        herkunft.geaendert = geaendert;
    }
    schreiben(p, &mk)?;

    let satz_text = match aenderungen.as_slice() {
        [eine] => format!("{eine} (Muster)"),
        viele => format!("{}: {} Werte im Muster", g.name, viele.len()),
    };
    let mut felder = Map::new();
    felder.insert("muster".into(), json!(muster));
    felder.insert("werte".into(), Value::Object(gesetzt));
    if !gesetzt_pegel.is_empty() {
        felder.insert("pegelDb".into(), Value::Object(gesetzt_pegel));
    }
    felder.insert("eigenerKlangAngelegt".into(), json!(angelegt));
    felder.insert("hinweise".into(), json!(hinweise));
    Ok(Ergebnis {
        satz: satz_text,
        felder,
    })
}

/// `geraetPreset` mit `muster`: setzt alle Werte und Pegel des Presets in den Satz des Musters;
/// Grundklang und übrige Muster bleiben.
pub(super) fn preset_im_muster(
    p: &mut Project,
    wunsch: &Value,
    muster: &str,
) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetPreset";
    muster_pruefen(p, muster)?;
    let id = text(wunsch, "geraet", TAT)?;
    let kennung = text(wunsch, "kennung", TAT)?;
    let quelle = wunsch
        .get("quelle")
        .and_then(Value::as_str)
        .unwrap_or("werk");
    let geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let g = geraete.liste[gi].clone();
    let art = bekannte_art(&g)?;
    let (werk, eigen, anzeige) = match quelle {
        "werk" => {
            let preset = katalog::preset(art, kennung).ok_or_else(|| {
                Absage::Nicht(format!(
                    "Das Preset „{kennung}“ gehört nicht zu {}.",
                    art.def().anzeigename
                ))
            })?;
            (Some(preset), None, preset.name.to_string())
        }
        "eigen" => {
            let eigen = wunsch.get(EIGENES_PRESET).ok_or_else(|| {
                Absage::Nicht(format!(
                    "Ein eigenes Preset „{kennung}“ für {} gibt es nicht.",
                    art.def().anzeigename
                ))
            })?;
            (None, Some(eigen), kennung.to_string())
        }
        _ => {
            return Err(Absage::Form(format!("{TAT}: quelle ist werk oder eigen")));
        }
    };
    let mut mk = lesen(p).map_err(Absage::Nicht)?.unwrap_or_else(leer);
    // Der bisherige wirksame Satz liefert den Pegel, wo ein eigenes Preset keinen trägt.
    let bisher = wirksamer_satz(p, &mk, &g, art, Some(muster));
    let mut satz = Geraetsatz {
        preset: Some(Presetherkunft {
            quelle: quelle.into(),
            kennung: werk.map_or(kennung, |w| w.kennung).into(),
            geaendert: false,
            rest: Map::new(),
        }),
        spuren: BTreeMap::new(),
        rest: Map::new(),
    };
    let mut werte = Map::new();
    let mut pegel = Map::new();
    let mut ohne_spur = Vec::new();
    for platz in &g.rollen {
        let Some(def) = art.def().rolle(&platz.rolle) else {
            continue;
        };
        let index = match rollenspur(p, &g, art, def.rolle) {
            Ok((index, _)) => index,
            Err(_) => {
                ohne_spur.push(def.anzeigename);
                continue;
            }
        };
        let spur = p.tracks[index].id.0.clone();
        let mut rollenwerte = Map::new();
        for param in katalog::tafel(def.stimme) {
            let wert = match (werk, eigen) {
                (Some(preset), _) => presetwert(preset, def.rolle, param),
                (None, Some(eigen)) => eigener_wert(eigen, def.rolle, param),
                (None, None) => param.vorgabe,
            };
            rollenwerte.insert(param.kennung.into(), json!(wert));
        }
        let bisher_db = bisher
            .spuren
            .get(&spur)
            .and_then(|s| s.pegel_db)
            .unwrap_or(p.tracks[index].channel.gain_db);
        let db = match (werk, eigen) {
            (Some(preset), _) => presetpegel(preset, def.rolle),
            (None, Some(eigen)) => eigener_pegel(eigen, def.rolle).unwrap_or(bisher_db),
            (None, None) => bisher_db,
        };
        satz.spuren.insert(
            spur,
            Spursatz {
                werte: rollenwerte.clone(),
                pegel_db: Some(db),
                rest: Map::new(),
            },
        );
        werte.insert(def.rolle.into(), Value::Object(rollenwerte));
        pegel.insert(def.rolle.into(), json!(db));
    }
    mk.muster
        .entry(muster.to_string())
        .or_default()
        .geraete
        .insert(g.id.clone(), satz);
    schreiben(p, &mk)?;
    let mut hinweise = Vec::new();
    if !ohne_spur.is_empty() {
        hinweise.push(format!(
            "Ohne Spur, darum nicht gesetzt: {}.",
            ohne_spur.join(", ")
        ));
    }
    let mut felder = Map::new();
    felder.insert("muster".into(), json!(muster));
    felder.insert("werte".into(), Value::Object(werte));
    felder.insert("pegelDb".into(), Value::Object(pegel));
    felder.insert("hinweise".into(), json!(hinweise));
    // Die Herkunft im Klangsatz des Musters: für die Kopie der Oberfläche, additiv.
    felder.insert(
        "preset".into(),
        json!({"quelle": quelle, "kennung": werk.map_or(kennung, |w| w.kennung), "geaendert": false}),
    );
    Ok(Ergebnis {
        satz: format!("{}: Preset {anzeige} (Muster)", g.name),
        felder,
    })
}

/// Nimmt die Einträge eines entfernten Geräts aus allen Mustern (`geraetEntfernen`).
pub(super) fn geraet_vergessen(p: &mut Project, geraet: &str) -> Result<(), Absage> {
    let Some(mut mk) = lesen(p).map_err(Absage::Nicht)? else {
        return Ok(());
    };
    let mut geaendert = false;
    for klang in mk.muster.values_mut() {
        geaendert |= klang.geraete.remove(geraet).is_some();
    }
    if !geaendert {
        return Ok(());
    }
    mk.muster
        .retain(|_, k| !k.geraete.is_empty() || !k.rest.is_empty());
    schreiben(p, &mk)
}

#[cfg(test)]
#[path = "musterklang_tests.rs"]
mod tests;
