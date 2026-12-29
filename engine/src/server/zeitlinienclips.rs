//! Steuerpfad der Zeitlinienclips.
//!
//! Der Schlüssel trägt den Quellschlüssel der Fassung — eine getauschte Datei ist
//! ein anderer Schlüssel und nie der alte Puffer.
//!
//! Ein Kompilat: Geplant werden die Fenster aus der Übersetzung, die danach
//! geschaltet wird ([`plane`]). Der Vorrat nennt trotzdem Projektrevision und je
//! Fenster Kennung und Handle, und `ws.rs` bindet ihn nur an den Plan, der
//! dieselben trägt; dann geht die Bank mit der Epoche der Aktivierung im Stapel vor
//! der Planfreigabe in den Callback. Sonst fällt der Vorrat hier auf dem
//! Steuerpfad, und die Warnung bleibt.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use super::AppState;
use crate::audio::{
    ClipEinstieg, ClipFenster, ClipHuelle, ClipInstanz, ZEITLINIEN_CLIP_BYTES_MAX,
    ZEITLINIEN_CLIP_FENSTER_MAX, ZEITLINIEN_CLIP_INSTANZEN_MAX, ZeitlinienPcm,
};
use crate::decode::TrackPuffer;
use crate::projekt::planung::{GLOBAL_ADDRESS, ObjectHandle};
use crate::projekt::{ClipContent, ObjectId};
use crate::ressourcen::broker::Erzeugt;
use crate::ressourcen::{Bedarf, Jobklasse, Ressourcenart, Ressourcenschluessel};
use crate::schnitt::arrangement::AudioAbschnitt;

/// Verfahrensrevision der Zeitlinienfenster im Cache — getrennt von den
/// Deckblöcken (`PCM_STREAM_VERFAHREN_REVISION`), damit derselbe
/// Quellschlüssel nie einen fremd getypten Wert trifft.
const VERFAHRENS_REVISION: u32 = 1370;
const VERFAHRENS_REVISION_EIGEN: u32 = 1490;
/// Das Dekodieren der Fenster ist hörbares Vorladen.
const PCM_KLASSE: Jobklasse = Jobklasse::HoerbaresVorladen;
/// 1 200 × 25 ms = 30 s, dieselbe Frist wie die Aktivierung.
const KAPAZITAETSRETRIES: usize = 1_200;

/// Ein Fenster, wie das Kompilat es verlangt, in Frames der Quelle.
#[derive(Debug, Clone, PartialEq)]
struct Wunsch {
    source_id: ObjectId,
    source: ObjectHandle,
    ort: String,
    rate: u32,
    von: u64,
    bis: u64,
    anfragen: usize,
}

/// Ein eigenes Fenster: was der Worker braucht, um den Clip Frame für Frame so zu lesen wie der Bounce. Alle
/// Zahlen stammen aus dem Abschnitt des Bounce (`audio_abschnitte`).
#[derive(Debug, Clone)]
struct EigenWunsch {
    source_id: ObjectId,
    source: ObjectHandle,
    ort: String,
    /// Die Rate der Quelle laut Projekt; beim Laden gegen den Dateikopf geprüft.
    rate: u32,
    /// Aus der gedehnten Quelle (`ws::quellbasis_mit_fassung`, dieselbe Bedingung wie dort), sonst aus der
    /// Originalquelle.
    gedehnt: bool,
    dehnung: f64,
    lokal: Option<Arc<crate::schnitt_warp::WarpAbbildung>>,
    /// Der Quellstart des Abschnitts in Originalsekunden, mit Versatz (`quellstart_mit_versatz`).
    quelle_start_s: f64,
    kopf: i64,
    /// Der erste Fensterframe (der `ClipStart`) relativ zum sichtbaren Anfang des Abschnitts — `k` des Bounce.
    erster: i64,
    /// Die sichtbare Länge des Abschnitts in Ausgabeframes; dahinter mischt der Bounce nichts.
    sichtbar: u64,
    frames: u64,
}

#[derive(Debug, Clone)]
struct InstanzWunsch {
    container: ObjectHandle,
    occurrence: u32,
    huelle: Option<ClipHuelle>,
    eigen: Option<EigenWunsch>,
    /// Der Pegel des Bounce samt Polarität (`AudioAbschnitt::clip.gain`).
    pegel: Option<f32>,
    /// Braucht ein eigenes Fenster, hat aber keinen Abschnitt im Bounce: still statt falsch.
    stumm: bool,
}

#[derive(Debug)]
pub(super) struct Geplant {
    wuensche: Vec<Wunsch>,
    anfragen: usize,
    instanzen: Vec<InstanzWunsch>,
    grund: Option<String>,
}

/// Was ein Vorrat an die Bank gibt: Fenster, Instanzen, ungebundene Anfragen, Grund.
pub(super) type Bankteile = (Vec<ClipFenster>, Vec<ClipInstanz>, usize, Option<String>);

/// Die geladenen Fenster einer Aktivierung, noch ohne Epoche.
pub(super) struct Clipvorrat {
    revision: String,
    fenster: Vec<(ObjectId, ObjectHandle, ClipFenster)>,
    /// Hülle und Einstieg je Clipinstanz; die Indizes zeigen in `fenster`.
    instanzen: Vec<ClipInstanz>,
    /// Fensteranfragen der globalen Arrangementzeitlinie, die nicht gebunden sind.
    ungebunden: usize,
    grund: Option<String>,
}

impl Clipvorrat {
    /// Die Fenster für die Bank — nur, wenn das Kompilat der Aktivierung
    /// dasselbe ist wie das, aus dem der Vorrat stammt (Revision und je
    /// Kennung derselbe Handle). Sonst `Err` mit dem Grund; der Vorrat fällt
    /// beim Aufrufer auf dem Steuerpfad.
    pub(super) fn fuer_plan(
        self,
        revision: Option<&str>,
        quellen: &[(ObjectId, ObjectHandle)],
    ) -> Result<Bankteile, String> {
        if revision != Some(self.revision.as_str()) {
            return Err("Das Projekt hat sich zwischen Laden und Aktivieren geändert".into());
        }
        let passt = self
            .fenster
            .iter()
            .all(|(id, handle, _)| quellen.iter().any(|(i, h)| i == id && h == handle));
        if !passt {
            return Err("Die Quellen des Projekts passen nicht mehr zum Kompilat".into());
        }
        Ok((
            self.fenster.into_iter().map(|(_, _, f)| f).collect(),
            self.instanzen,
            self.ungebunden,
            self.grund,
        ))
    }
}

/// Der Audioabschnitt des Bounce, in dem der `ClipStart` eines Clips liegt: dieselbe Spur, dieselbe Quelle, der
/// Startframe im sichtbaren Teil (ein Frame Spiel für die Rundung zwischen Projektuhr und Referenztakt). Bei
/// einer Überlappung gewinnt der Abschnitt, der zuletzt beginnt — der Clip selbst, nicht sein Vorgänger; ein
/// Kettenglied (`lege_kanonische_ketten_zusammen`) findet die Kette, in der es liegt.
fn passender_abschnitt<'a>(
    abschnitte: &'a [AudioAbschnitt],
    spur: &ObjectId,
    quelle: &ObjectId,
    frame: u64,
) -> Option<&'a AudioAbschnitt> {
    abschnitte
        .iter()
        .filter(|a| {
            let von = a.clip.start as u64;
            let bis = von.saturating_add(a.clip.laenge as u64);
            a.adresse.track == *spur
                && a.source_ids.contains(&quelle.0)
                && von <= frame.saturating_add(1)
                && frame < bis
        })
        .max_by_key(|a| a.clip.start)
}

/// Gedehnt im Sinn des Bounce: dieselbe Bedingung wie `ws::quellbasis_mit_fassung`.
fn ist_gedehnt(a: &AudioAbschnitt) -> bool {
    crate::schnitt_warp::dehnung_sauber(a.clip.dehnung) != 1.0
        || a.clip
            .lokaler_warp
            .as_ref()
            .is_some_and(|m| !m.ist_identisch())
}

/// Die Fenster einer Adresse, dedupliziert, und je Clipinstanz Hülle und Warp. `None`: Es gibt dort nichts zu
/// binden (an 255 führt ein globaler Sequenzer, oder kein Audioclip). Ein Deck trägt Fenster nur, wenn das
/// Arrangement es führt — der Übersetzer legt sie sonst gar nicht an.
fn wuensche(
    projekt: &crate::projekt::Project,
    plan: &crate::projekt::planung::ProjectPlan,
    adresse: u8,
    rate: u32,
    abschnitte: Result<&[AudioAbschnitt], &str>,
) -> Option<Geplant> {
    if adresse == GLOBAL_ADDRESS && plan.global_sequencer.is_some() {
        return None;
    }
    let mut anfragen = 0;
    let mut liste: Vec<Wunsch> = Vec::new();
    let mut instanzen: Vec<InstanzWunsch> = Vec::new();
    let mut grund = abschnitte
        .err()
        .map(|e| format!("Clipfades und Warp nicht gebunden: {e}"));
    for fenster in plan
        .resource_windows
        .iter()
        .filter(|f| f.deck_address == adresse)
    {
        anfragen += 1;
        let Some(id) = plan.registry.kennung(fenster.source) else {
            continue;
        };
        let clip = plan
            .registry
            .kennung(fenster.clip)
            .and_then(|cid| projekt.clips.iter().find(|c| &c.id == cid));
        // Was das Projekt dehnen will — die Antwort, solange kein Abschnitt des Bounce genauer ist.
        let warp_im_projekt = clip.is_some_and(|c| match &c.content {
            ClipContent::Audio { warp, .. } => {
                warp.enabled
                    && (crate::schnitt_warp::dehnung_sauber(warp.ratio) != 1.0
                        || warp.context.is_some()
                        || !warp.markers.is_empty())
            }
            _ => false,
        });
        let still = InstanzWunsch {
            container: fenster.clip,
            occurrence: fenster.occurrence,
            huelle: None,
            eigen: None,
            pegel: None,
            stumm: true,
        };
        let Some(quelle) = projekt.sources.iter().find(|s| &s.id == id) else {
            if warp_im_projekt {
                instanzen.push(still);
            }
            continue;
        };
        let Some(format) = quelle.format.as_ref().filter(|f| f.sample_rate > 0) else {
            if warp_im_projekt {
                instanzen.push(still);
            }
            continue;
        };
        let abschnitt = match (clip, abschnitte) {
            (Some(c), Ok(a)) => passender_abschnitt(a, &c.track_id, id, fenster.start_frame),
            _ => None,
        };
        // Ohne jede Kante (Blende 0, Mindesthülle 0) keine Hülle.
        let huelle = abschnitt.and_then(|a| {
            let (anfang, laenge, ein, aus) = a.huelle();
            (ein.n > 0 || aus.n > 0).then_some(ClipHuelle {
                ab: (fenster.start_frame as i64).saturating_sub(anfang).max(0) as usize,
                laenge,
                ein,
                aus,
            })
        });
        let r = f64::from(format.sample_rate);
        // Derselbe Startframe wie im Ereignis (`entfalte_clip`: gerundet);
        // das Fenster schliesst ihn immer ein.
        let start = (fenster.source_start.0 * r).round().max(0.0) as u64;
        let von = (fenster.source_start.0 * r).floor().max(0.0) as u64;
        let bis = ((fenster.source_end.0 * r).ceil().max(0.0) as u64).max(start + 1);
        match abschnitt {
            // Ohne Abschnitt: Ein gedehnter Clip bleibt still (ungedehnt wäre falsch), sonst der schlichte Weg.
            None if warp_im_projekt => {
                grund = Some("Ein gedehnter Clip hat keinen Abschnitt im Bounce".into());
                instanzen.push(still);
                continue;
            }
            None => {}
            Some(a) => {
                let (anfang, ..) = a.huelle();
                let eigen = EigenWunsch {
                    source_id: id.clone(),
                    source: fenster.source,
                    ort: quelle.location.clone(),
                    rate: format.sample_rate,
                    gedehnt: ist_gedehnt(a),
                    dehnung: a.clip.dehnung,
                    lokal: a.clip.lokaler_warp.clone(),
                    quelle_start_s: a.clip.quelle_start_s,
                    kopf: a.clip.start as i64 - anfang,
                    erster: fenster.start_frame as i64 - a.clip.start as i64,
                    sichtbar: a.clip.laenge as u64,
                    frames: fenster.end_frame.saturating_sub(fenster.start_frame),
                };
                // Der Pegel des `ClipStart` (`entfalte_clip`) gegen den des Bounce.
                let ereignis = clip.map(|c| 10.0f32.powf(c.gain_db as f32 / 20.0).to_bits());
                let pegel_anders = ereignis != Some(a.clip.gain.to_bits());
                if !liest_schlicht(&eigen, rate, start, bis) {
                    instanzen.push(InstanzWunsch {
                        container: fenster.clip,
                        occurrence: fenster.occurrence,
                        huelle,
                        eigen: Some(eigen),
                        pegel: Some(a.clip.gain),
                        stumm: false,
                    });
                    continue;
                }
                if huelle.is_some() || pegel_anders {
                    instanzen.push(InstanzWunsch {
                        container: fenster.clip,
                        occurrence: fenster.occurrence,
                        huelle,
                        eigen: None,
                        pegel: Some(a.clip.gain),
                        stumm: false,
                    });
                }
            }
        }
        let wunsch = Wunsch {
            source_id: id.clone(),
            source: fenster.source,
            ort: quelle.location.clone(),
            rate: format.sample_rate,
            von: von.min(start),
            bis,
            anfragen: 1,
        };
        match liste
            .iter_mut()
            .find(|w| w.source == wunsch.source && w.von == wunsch.von && w.bis == wunsch.bis)
        {
            Some(w) => w.anfragen += 1,
            None => liste.push(wunsch),
        }
    }
    (anfragen > 0).then_some(Geplant {
        wuensche: liste,
        anfragen,
        instanzen,
        grund,
    })
}

/// Lesestart und Schritt des Bounce: `Quelle::binde_basis` (Quellstart mitgedehnt mal Rate, Schritt = Rate der
/// gelesenen Quelle / Geräterate) und `AudioBereit::binde` (dazu der vorn beschnittene Teil mal Schritt) —
/// dieselben Zeilen in derselben Reihenfolge, damit jede Lesestelle dasselbe `f64` ist wie im Bounce.
fn lesestart(w: &EigenWunsch, basisrate: u32, geraeterate: u32) -> (f64, f64) {
    let rate = f64::from(basisrate);
    let schritt = rate / f64::from(geraeterate.max(1));
    let mut start =
        crate::schnitt_warp::quellstart(w.quelle_start_s, w.dehnung, w.lokal.as_deref()) * rate;
    start += w.kopf as f64 * schritt;
    (start, schritt)
}

/// Die Stellen `k` (relativ zum sichtbaren Anfang des Abschnitts), an denen der Bounce für dieses Fenster mischt.
fn mischstellen(w: &EigenWunsch) -> std::ops::Range<i64> {
    let von = w.erster.max(0);
    let bis = w
        .erster
        .saturating_add(w.frames as i64)
        .min(w.sichtbar as i64);
    von..bis.max(von)
}

/// Liest der schlichte Weg genau, was der Bounce liest?
fn liest_schlicht(w: &EigenWunsch, geraeterate: u32, start: u64, bis: u64) -> bool {
    if w.gedehnt || w.rate != geraeterate || w.erster < 0 {
        return false;
    }
    let (q, schritt) = lesestart(w, w.rate, geraeterate);
    let stellen = mischstellen(w);
    let pos = q + (stellen.start as f64) * schritt;
    let noetig = (stellen.end - stellen.start) as u64;
    pos.is_finite()
        && pos >= 0.0
        && stellen.start == w.erster
        && pos.round() as u64 == start
        && bis >= start.saturating_add(noetig)
}

/// Die Frames der gelesenen Quelle, die das Fenster braucht: von der ersten bis zur letzten Lesestelle, nach
/// beiden Seiten um die Reichweite des Wandlerkerns (`reichweite_fest`, bei gleicher Rate 1) und einen Frame mehr,
/// auf `[0, quelle_frames)` begrenzt. `None`: Der Clip liest dort nichts (ganz vor dem Anfang oder hinter dem Ende
/// der Quelle).
fn lesebereich(w: &EigenWunsch, q: f64, schritt: f64, quelle_frames: u64) -> Option<(u64, u64)> {
    let stellen = mischstellen(w);
    if stellen.is_empty() || !schritt.is_finite() || schritt <= 0.0 {
        return None;
    }
    let erste = q + (stellen.start as f64) * schritt;
    let letzte = q + ((stellen.end - 1) as f64) * schritt;
    if !erste.is_finite() || !letzte.is_finite() || letzte < 0.0 {
        return None;
    }
    let rand = crate::audio::dsp::reichweite_fest(schritt) as u64 + 1;
    let von = (erste.max(0.0).floor() as u64).saturating_sub(rand);
    let bis = (letzte.floor() as u64)
        .saturating_add(rand + 1)
        .min(quelle_frames);
    (bis > von).then_some((von, bis))
}

/// Das eigene Fenster, Frame für Frame wie der Bounce: dieselbe Lesestelle (`q + k · schritt`,
/// `mische_fenster_mit_leser`), dieselbe Stille vor dem Anfang (`pos < 0`) und hinter dem Ende der Quelle
/// (`hinter_der_quelle`, danach nichts mehr), derselbe Lesekopf der Offlinestufe (`mit_render_lesekopf`: gleiche
/// Rate reicht `round(pos)` durch, sonst der Wandlerkern). Der Ring des Lesekopfs ist kein Zustand des Klangs; der
/// Wert an einer Stelle hängt nur von Stelle, Schritt und Quelle ab. Ergebnis: verschränktes Stereo in Geräterate,
/// ein Frame je Ausgabeframe ab dem `ClipStart`, `w.frames` lang.
fn rendere_eigen(
    w: &EigenWunsch,
    q: f64,
    schritt: f64,
    quelle_frames: u64,
    mut lies: impl FnMut(u64) -> Option<(f32, f32)>,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    let n = usize::try_from(w.frames).map_err(|_| "Das eigene Fenster ist zu lang")?;
    let mut pcm = vec![0.0f32; n * 2];
    let stellen = mischstellen(w);
    let mut fehlt = false;
    let mut abgebrochen = false;
    crate::audio::dsp::mit_render_lesekopf(schritt, |kopf| {
        for k in stellen.clone() {
            if k % 8_192 == 0 && abbruch() {
                abgebrochen = true;
                return;
            }
            let pos = q + (k as f64) * schritt;
            if pos < 0.0 {
                continue;
            }
            let i = pos.floor() as usize;
            if crate::schnitt::hinter_der_quelle(i as u64, quelle_frames) {
                break;
            }
            let wert = kopf.lies_fest(pos, schritt, |f| {
                if f < 0 || f as u64 >= quelle_frames {
                    return Some((0.0, 0.0));
                }
                let v = lies(f as u64);
                fehlt |= v.is_none();
                v
            });
            let Some((l, r)) = wert else {
                continue;
            };
            let j = (k - w.erster) as usize;
            pcm[j * 2] = l;
            pcm[j * 2 + 1] = r;
        }
    });
    if abgebrochen {
        return Err("Das eigene Fenster wurde abgebrochen".into());
    }
    if fehlt {
        return Err("Die Quelle hat das eigene Fenster nicht vollständig geliefert".into());
    }
    Ok(pcm)
}

/// Der Parameterteil des Cacheschlüssels eines eigenen Fensters: alles, was seinen Inhalt bestimmt — Quellstart
/// als Bitfolge, Dehnung und lokaler Warp (`quellschluessel`), Lage im Abschnitt, Längen, Geräterate.
fn digest_eigen(w: &EigenWunsch, geraeterate: u32) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for teil in [
        w.quelle_start_s.to_bits(),
        crate::schnitt_warp::quellschluessel(w.dehnung, w.lokal.as_deref()),
        w.kopf as u64,
        w.erster as u64,
        w.sichtbar,
        w.frames,
        u64::from(geraeterate),
        u64::from(w.gedehnt),
    ] {
        for byte in teil.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

fn fnv(mut hash: u64, bytes: &[u8]) -> u64 {
    for byte in bytes.iter().copied().chain([0xff]) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x100_0000_01b3);
    }
    hash
}

/// Der stabile Schlüssel eines Fensters: die Kennung der Quelle und der Cacheschlüssel des Fensters — Fassung
/// (Fingerabdruck und Decoder), Verfahren (Original oder gedehnt), Lage und Länge, bei einem gedehnten auch die
/// Dehnung. Gleicher Schlüssel heißt: Frame für Frame derselbe Inhalt ab demselben ersten Frame, gleich in welchem
/// Kompilat und unter welchem Handle. Danach hängt der Callback beim nahtlosen Tausch klingende Stimmen um.
fn fensterschluessel(kennung: &ObjectId, r: &Ressourcenschluessel) -> u64 {
    let mut hash = fnv(0xcbf2_9ce4_8422_2325, kennung.0.as_bytes());
    hash = fnv(hash, r.quelle.algorithmus.as_bytes());
    hash = fnv(hash, r.quelle.fingerprint.as_bytes());
    hash = fnv(hash, &r.quelle.decoder_revision.to_le_bytes());
    hash = fnv(hash, &r.verfahrens_revision.to_le_bytes());
    fnv(hash, &r.parameter_digest.to_le_bytes())
}

fn digest(von: u64, laenge: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for teil in [von, laenge] {
        for byte in teil.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

/// Ein Fenster: Quelle halten, Ausschnitt im Broker dekodieren, Leihe zurück.
async fn lade(state: &Arc<AppState>, w: &Wunsch) -> Result<ClipFenster, String> {
    let pfad = PathBuf::from(&w.ort);
    let pfad = if pfad.is_absolute() {
        pfad
    } else {
        super::projekte::ordner().join(pfad)
    };
    let pfad = super::ws::pfad_erlaubt(&pfad, state)?;
    let (quelle, anker) =
        super::deck_stream::quelle_gehalten_anfordern(state, pfad, PCM_KLASSE, None, || false)
            .await
            .map_err(|e| e.to_string())?;
    let quelle = quelle.mit_anker(anker);
    let info = quelle.info();
    if info.abtastrate != w.rate {
        return Err(format!(
            "Die Quelle hat {} Hz, das Projekt nennt {} Hz",
            info.abtastrate, w.rate
        ));
    }
    let frames = info
        .frames
        .ok_or("Die Länge der Quelle ist nicht bekannt")?;
    let bis = w.bis.min(frames);
    if bis <= w.von {
        return Err("Das Fenster liegt hinter dem Ende der Quelle".into());
    }
    let laenge = bis - w.von;
    let bytes = laenge
        .checked_mul(2 * size_of::<f32>() as u64)
        .filter(|b| *b <= ZEITLINIEN_CLIP_BYTES_MAX)
        .ok_or("Das Fenster braucht mehr als 64 MiB PCM")?;
    let max_bytes = usize::try_from(bytes).map_err(|_| "Das Fenster ist zu groß")?;
    let schluessel = Ressourcenschluessel {
        quelle: quelle.schluessel().clone(),
        art: Ressourcenart::PcmFenster,
        verfahrens_revision: VERFAHRENS_REVISION,
        parameter_digest: digest(w.von, laenge),
    };
    let rate = info.abtastrate;
    let von = w.von;
    let mut versuch = 0;
    let leihe = loop {
        let q = quelle.clone();
        let ergebnis = state
            .ressourcen()
            .anfordern(
                Bedarf {
                    klasse: PCM_KLASSE,
                    cpu_einheiten: 1,
                    io_einheiten: 1,
                    bytes_spitze: bytes + crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES,
                    bytes_ergebnis_max: bytes,
                    ergebnis: Some(schluessel.clone()),
                    absicht: None,
                },
                move |schein| -> Result<Erzeugt<ZeitlinienPcm>, String> {
                    let pcm = q
                        .ausschnitt_dekodieren(von, laenge, max_bytes, &mut || {
                            schein.soll_abbrechen()
                        })
                        .map_err(|e| e.to_string())?;
                    let n = pcm.len() / 2;
                    if n as u64 != laenge || pcm.iter().any(|x| !x.is_finite()) {
                        return Err("Die Quelle hat das Fenster nicht vollständig geliefert".into());
                    }
                    let track =
                        Arc::new(TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, n));
                    Ok(Erzeugt::neu(
                        ZeitlinienPcm {
                            track,
                            von_frame: von,
                        },
                        bytes,
                    ))
                },
            )
            .await;
        match ergebnis {
            Err(e) if super::ws::ist_broker_kapazitaet(&e) && versuch < KAPAZITAETSRETRIES => {
                versuch += 1;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            anderes => break anderes.map_err(|e| e.to_string())?,
        }
    };
    let stabil = fensterschluessel(&w.source_id, &schluessel);
    Ok(ClipFenster::aus_leihe(w.source, leihe, stabil))
}

/// Woraus ein eigenes Fenster liest: die gedehnte Quelle im Speicher oder die gehaltene Originalquelle.
#[derive(Clone)]
enum Basis {
    Gedehnt(crate::ressourcen::RessourcenLeihe<TrackPuffer>),
    Original(crate::ressourcen::pcm_stream::PcmQuelle),
}

/// Ein eigenes Fenster: die gelesene Quelle halten. Das Fenster ist in Geräterate.
async fn lade_eigen(
    state: &Arc<AppState>,
    w: &EigenWunsch,
    geraeterate: u32,
) -> Result<ClipFenster, String> {
    let pfad = PathBuf::from(&w.ort);
    let pfad = if pfad.is_absolute() {
        pfad
    } else {
        super::projekte::ordner().join(pfad)
    };
    let pfad = super::ws::pfad_erlaubt(&pfad, state)?;
    let bytes = w
        .frames
        .checked_mul(2 * size_of::<f32>() as u64)
        .filter(|b| *b > 0 && *b <= ZEITLINIEN_CLIP_BYTES_MAX)
        .ok_or("Das eigene Fenster ist leer oder braucht mehr als 64 MiB PCM")?;
    let (quellschluessel, digest_basis, basisrate, quelle_frames, basis) = if w.gedehnt {
        let (basis, _) = super::ws::quellbasis_mit_fassung(
            state,
            pfad,
            w.dehnung,
            w.lokal.clone(),
            PCM_KLASSE,
            Arc::new(|| false),
        )
        .await?;
        let crate::schnitt_spieler::Quellbasis::Warp(gedehnt) = basis else {
            return Err("Die Quelle ist für diesen Clip nicht gedehnt".into());
        };
        let s = gedehnt.schluessel();
        (
            s.quelle.clone(),
            s.parameter_digest.rotate_left(17),
            gedehnt.abtastrate(),
            gedehnt.frames() as u64,
            Basis::Gedehnt(gedehnt),
        )
    } else {
        let (quelle, anker) =
            super::deck_stream::quelle_gehalten_anfordern(state, pfad, PCM_KLASSE, None, || false)
                .await
                .map_err(|e| e.to_string())?;
        let quelle = quelle.mit_anker(anker);
        let info = quelle.info();
        let frames = info
            .frames
            .ok_or("Die Länge der Quelle ist nicht bekannt")?;
        (
            quelle.schluessel().clone(),
            0,
            info.abtastrate,
            frames,
            Basis::Original(quelle),
        )
    };
    if basisrate != w.rate {
        return Err(format!(
            "Die Quelle hat {basisrate} Hz, das Projekt nennt {} Hz",
            w.rate
        ));
    }
    let (q, schritt) = lesestart(w, basisrate, geraeterate);
    // Nur die Originalquelle wird hier dekodiert: der Bereich, den Lesestellen und Wandlerkern brauchen.
    let bereich = match &basis {
        Basis::Original(_) => lesebereich(w, q, schritt, quelle_frames),
        Basis::Gedehnt(_) => None,
    };
    let dekodiert = bereich.map_or(Some(0), |(von, bis)| {
        (bis - von)
            .checked_mul(2 * size_of::<f32>() as u64)
            .filter(|b| *b <= ZEITLINIEN_CLIP_BYTES_MAX)
    });
    let dekodiert = dekodiert.ok_or("Der Lesebereich braucht mehr als 64 MiB PCM")?;
    let max_dekodiert = usize::try_from(dekodiert).map_err(|_| "Der Lesebereich ist zu groß")?;
    let original = matches!(basis, Basis::Original(_));
    let schluessel = Ressourcenschluessel {
        quelle: quellschluessel,
        art: Ressourcenart::PcmFenster,
        verfahrens_revision: VERFAHRENS_REVISION_EIGEN,
        parameter_digest: digest_eigen(w, geraeterate) ^ digest_basis,
    };
    let mut versuch = 0;
    let leihe = loop {
        let b = basis.clone();
        let wunsch = w.clone();
        let ergebnis = state
            .ressourcen()
            .anfordern(
                Bedarf {
                    klasse: PCM_KLASSE,
                    cpu_einheiten: 1,
                    io_einheiten: if original { 1 } else { 0 },
                    bytes_spitze: bytes
                        + dekodiert
                        + if original {
                            crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES
                        } else {
                            0
                        },
                    bytes_ergebnis_max: bytes,
                    ergebnis: Some(schluessel.clone()),
                    absicht: None,
                },
                move |schein| -> Result<Erzeugt<ZeitlinienPcm>, String> {
                    let mut abbruch = || schein.soll_abbrechen();
                    let pcm = match (&b, bereich) {
                        (Basis::Gedehnt(g), _) => rendere_eigen(
                            &wunsch,
                            q,
                            schritt,
                            quelle_frames,
                            |i| Some(g.frame(i as usize)),
                            &mut abbruch,
                        )?,
                        (Basis::Original(quelle), Some((von, bis))) => {
                            let roh = quelle
                                .ausschnitt_dekodieren(von, bis - von, max_dekodiert, &mut || {
                                    schein.soll_abbrechen()
                                })
                                .map_err(|e| e.to_string())?;
                            if roh.len() as u64 != (bis - von) * 2
                                || roh.iter().any(|x| !x.is_finite())
                            {
                                return Err(
                                    "Die Quelle hat den Lesebereich nicht vollständig geliefert"
                                        .into(),
                                );
                            }
                            rendere_eigen(
                                &wunsch,
                                q,
                                schritt,
                                quelle_frames,
                                |i| {
                                    let j = usize::try_from(i.checked_sub(von)?).ok()?;
                                    Some((*roh.get(j * 2)?, *roh.get(j * 2 + 1)?))
                                },
                                &mut abbruch,
                            )?
                        }
                        // Der Clip liest nichts aus der Quelle (ganz davor oder dahinter): Stille wie im Bounce.
                        (Basis::Original(_), None) => rendere_eigen(
                            &wunsch,
                            q,
                            schritt,
                            quelle_frames,
                            |_| None,
                            &mut abbruch,
                        )?,
                    };
                    let n = pcm.len() / 2;
                    let track = Arc::new(TrackPuffer::aus_samples(
                        pcm.into_boxed_slice(),
                        2,
                        geraeterate,
                        n,
                    ));
                    Ok(Erzeugt::neu(
                        ZeitlinienPcm {
                            track,
                            von_frame: 0,
                        },
                        bytes,
                    ))
                },
            )
            .await;
        match ergebnis {
            Err(e) if super::ws::ist_broker_kapazitaet(&e) && versuch < KAPAZITAETSRETRIES => {
                versuch += 1;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            anderes => break anderes.map_err(|e| e.to_string())?,
        }
    };
    let stabil = fensterschluessel(&w.source_id, &schluessel);
    Ok(ClipFenster::aus_leihe_eigen(w.source, leihe, stabil))
}

/// `None`: Dort ist nichts zu binden; dann entstehen auch die Abschnitte des Bounce nicht.
pub(super) fn plane(
    projekt: &crate::projekt::Project,
    plan: &crate::projekt::planung::ProjectPlan,
    adresse: u8,
    rate: u32,
) -> Option<Geplant> {
    if !plan
        .resource_windows
        .iter()
        .any(|f| f.deck_address == adresse)
    {
        return None;
    }
    // Die Abschnitte des Bounce: dieselben Kanten und derselbe Warp-Einstieg.
    let abschnitte = crate::schnitt::arrangement::audio_abschnitte(projekt, rate);
    wuensche(
        projekt,
        plan,
        adresse,
        rate,
        abschnitte.as_deref().map_err(String::as_str),
    )
}

/// Holt die Leihen dazu. `revision` ist die des Projekts, aus dem `geplant` stammt.
pub(super) async fn hole(
    state: &Arc<AppState>,
    revision: String,
    rate: u32,
    geplant: Geplant,
) -> Clipvorrat {
    let mut fenster = Vec::new();
    let mut gebunden = 0;
    let mut grund = geplant.grund.clone();
    for w in &geplant.wuensche {
        if fenster.len() >= ZEITLINIEN_CLIP_FENSTER_MAX {
            grund = Some(format!(
                "Mehr als {ZEITLINIEN_CLIP_FENSTER_MAX} Clipfenster in einer Zeitlinie"
            ));
            break;
        }
        match lade(state, w).await {
            Ok(f) => {
                gebunden += w.anfragen;
                fenster.push((w.source_id.clone(), w.source, f));
            }
            Err(e) => grund = Some(e),
        }
    }
    // Hülle, Pegel und Einstieg je Instanz; wer ein eigenes Fenster braucht, bekommt es hier.
    let mut instanzen = Vec::new();
    for iw in &geplant.instanzen {
        if instanzen.len() >= ZEITLINIEN_CLIP_INSTANZEN_MAX {
            grund = Some(format!(
                "Mehr als {ZEITLINIEN_CLIP_INSTANZEN_MAX} Clipinstanzen mit Hülle oder Warp"
            ));
            break;
        }
        let einstieg = match (&iw.eigen, iw.stumm) {
            (_, true) => ClipEinstieg::Stumm,
            (None, false) => ClipEinstieg::Quelle,
            (Some(w), false) => {
                if fenster.len() >= ZEITLINIEN_CLIP_FENSTER_MAX {
                    grund = Some(format!(
                        "Mehr als {ZEITLINIEN_CLIP_FENSTER_MAX} Clipfenster in einer Zeitlinie"
                    ));
                    ClipEinstieg::Stumm
                } else {
                    match lade_eigen(state, w, rate).await {
                        Ok(f) => {
                            gebunden += 1;
                            let index = fenster.len() as u16;
                            fenster.push((w.source_id.clone(), w.source, f));
                            ClipEinstieg::Eigen {
                                fenster: index,
                                pos: 0.0,
                            }
                        }
                        Err(e) => {
                            grund = Some(e);
                            ClipEinstieg::Stumm
                        }
                    }
                }
            }
        };
        instanzen.push(ClipInstanz {
            container: iw.container,
            occurrence: iw.occurrence,
            huelle: iw.huelle,
            einstieg,
            pegel: iw.pegel,
        });
    }
    Clipvorrat {
        revision,
        fenster,
        instanzen,
        ungebunden: geplant.anfragen.saturating_sub(gebunden),
        grund,
    }
}

/// Nur für Tests: baut die Bank einer Adresse wie [`plane`] und [`hole`] — dieselbe Planarbeit (`compile_project`,
/// `audio_abschnitte`, [`wuensche`]) und dieselbe Rechnung der eigenen Fenster ([`lesestart`], [`rendere_eigen`]) —,
/// nur ohne Haushalt: Fenster der Originalquelle werden aus `quelle` (der ganzen Originalquelle ab Frame 0)
/// geschnitten, eigene Fenster aus `quelle` oder `dehne(dehnung)` (dieselbe Quelle, gedehnt wie im Bounce) gerechnet.
#[cfg(test)]
pub(crate) fn bank_fuer_test(
    projekt: &crate::projekt::Project,
    rate: u32,
    adresse: u8,
    epoche: u32,
    quelle: &crate::decode::GeteilterTrack,
    dehne: &dyn Fn(f64) -> crate::decode::GeteilterTrack,
) -> Result<crate::audio::ZeitlinienClipbank, String> {
    let plan =
        crate::projekt::planung::compile_project(projekt, rate).map_err(|e| e.to_string())?;
    let abschnitte = crate::schnitt::arrangement::audio_abschnitte(projekt, rate);
    let geplant = wuensche(
        projekt,
        &plan,
        adresse,
        rate,
        abschnitte.as_deref().map_err(String::as_str),
    )
    .ok_or("An dieser Adresse ist nichts zu binden")?;
    if let Some(grund) = &geplant.grund {
        return Err(grund.clone());
    }
    let schneide = |t: &crate::decode::GeteilterTrack, von: u64, bis: u64| {
        let mut pcm = Vec::new();
        for i in von..bis {
            let (l, r) = t.frame(i as usize);
            pcm.push(l);
            pcm.push(r);
        }
        Arc::new(TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            2,
            t.abtastrate(),
            (bis - von) as usize,
        ))
    };
    // Der Schlüssel wie im Betrieb aus Kennung und Fensterlage; die Fassung ist hier die eine Testquelle.
    let test_schluessel = |id: &ObjectId, verfahren: u32, von: u64, laenge: u64, dehnung: f64| {
        fensterschluessel(
            id,
            &Ressourcenschluessel {
                quelle: crate::ressourcen::Quellschluessel {
                    algorithmus: "test".into(),
                    fingerprint: "zeitlinie".into(),
                    decoder_revision: 1,
                },
                art: Ressourcenart::PcmFenster,
                verfahrens_revision: verfahren,
                parameter_digest: digest(von, laenge) ^ dehnung.to_bits().rotate_left(17),
            },
        )
    };
    let mut fenster = Vec::new();
    for w in &geplant.wuensche {
        let bis = w.bis.min(quelle.frames() as u64);
        fenster.push(
            ClipFenster::fuer_test(w.source, w.von, schneide(quelle, w.von, bis)).mit_schluessel(
                test_schluessel(&w.source_id, VERFAHRENS_REVISION, w.von, bis - w.von, 1.0),
            ),
        );
    }
    let mut instanzen = Vec::new();
    for iw in &geplant.instanzen {
        let einstieg = match (&iw.eigen, iw.stumm) {
            (_, true) => ClipEinstieg::Stumm,
            (None, false) => ClipEinstieg::Quelle,
            (Some(w), false) => {
                // Dieselbe Rechnung wie `lade_eigen` im Worker, nur aus der Testquelle statt über den Haushalt.
                let basis = if w.gedehnt {
                    dehne(w.dehnung)
                } else {
                    Arc::clone(quelle)
                };
                let (q, schritt) = lesestart(w, basis.abtastrate(), rate);
                let pcm = rendere_eigen(
                    w,
                    q,
                    schritt,
                    basis.frames() as u64,
                    |i| Some(basis.frame(i as usize)),
                    &mut || false,
                )?;
                let n = pcm.len() / 2;
                let track = Arc::new(TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, n));
                fenster.push(
                    ClipFenster::fuer_test_eigen(w.source, 0, track).mit_schluessel(
                        test_schluessel(
                            &w.source_id,
                            VERFAHRENS_REVISION_EIGEN,
                            digest_eigen(w, rate),
                            w.frames,
                            w.dehnung,
                        ),
                    ),
                );
                ClipEinstieg::Eigen {
                    fenster: (fenster.len() - 1) as u16,
                    pos: 0.0,
                }
            }
        };
        instanzen.push(ClipInstanz {
            container: iw.container,
            occurrence: iw.occurrence,
            huelle: iw.huelle,
            einstieg,
            pegel: iw.pegel,
        });
    }
    crate::audio::ZeitlinienClipbank::neu(adresse, epoche, fenster)?.mit_instanzen(instanzen)
}

/// Nur für Tests: dieselbe Bank wie [`bank_fuer_test`], aber als Bank eines nahtlosen Tauschs für den
/// Planauftrag `auftrag` (`ZeitlinienClipbank::fuer_tausch`) — so, wie `ws.rs` sie vor dem Tausch schickt.
#[cfg(test)]
pub(crate) fn bank_fuer_tausch_test(
    projekt: &crate::projekt::Project,
    rate: u32,
    adresse: u8,
    auftrag: u64,
    quelle: &crate::decode::GeteilterTrack,
    dehne: &dyn Fn(f64) -> crate::decode::GeteilterTrack,
) -> Result<crate::audio::ZeitlinienClipbank, String> {
    let gebaut = bank_fuer_test(projekt, rate, adresse, 1, quelle, dehne)?;
    let (fenster, instanzen) = gebaut.in_teile();
    crate::audio::ZeitlinienClipbank::fuer_tausch(adresse, auftrag, fenster)?
        .mit_instanzen(instanzen)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{MusicalTime, SourceTime};

    /// Ein Audioclip auf der globalen Arrangementzeitlinie: Takt 0, eine Viertel lang (120 bpm: 24 000 Frames bei
    /// 48 kHz), Quellstart 0,25 s; wahlweise mit Blenden (1/8 Viertel S-Kurve ein, 1/16 equal power aus) und mit
    /// Warp-Dehnung 1,06 (der Bounce dehnt nur bis ±8 %, `dehnung_sauber`).
    fn projekt(fade: bool, warp: bool) -> crate::projekt::Project {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 1.0 }
                ]
            }),
            "warp",
        )
        .unwrap();
        p.sources[0].format = Some(crate::projekt::SourceFormat {
            sample_rate: 48_000,
            channels: 2,
            frames: Some(96_000),
        });
        let c = &mut p.clips[0];
        c.start = MusicalTime::ZERO;
        c.duration = MusicalTime::from_quarters(1.0).unwrap();
        if let ClipContent::Audio {
            source_start,
            source_duration,
            warp: w,
            ..
        } = &mut c.content
        {
            *source_start = SourceTime(0.25);
            if warp {
                w.enabled = true;
                w.ratio = 1.06;
                w.preserve_pitch = true;
                *source_duration = SourceTime(0.5 / 1.06);
            } else {
                *source_duration = SourceTime(0.5);
            }
        }
        if fade {
            c.fades.fade_in = MusicalTime::from_quarters(0.125).unwrap();
            c.fades.fade_out = MusicalTime::from_quarters(0.0625).unwrap();
            c.fades.in_curve = "sKurve".into();
            c.fades.out_curve = "equalPower".into();
        } else {
            c.fades.minimum_ms = 0.0;
        }
        p
    }

    fn geplant(p: &crate::projekt::Project) -> Geplant {
        let plan = crate::projekt::planung::compile_project(p, 48_000).unwrap();
        let abschnitte = crate::schnitt::arrangement::audio_abschnitte(p, 48_000);
        wuensche(
            p,
            &plan,
            GLOBAL_ADDRESS,
            48_000,
            abschnitte.as_deref().map_err(String::as_str),
        )
        .unwrap()
    }

    /// Der gedehnte Clip bekommt kein Fenster der Originalquelle, sondern einen Warp-Wunsch: Lesestelle 0,25 s ·
    /// 1,06 · 48 kHz = 12 720 gedehnte Frames, 24 000 Ausgabeframes — das sind rund 22 642 Originalframes, nicht 24 000.
    #[test]
    fn die_instanz_traegt_die_kanten_des_bounce_und_den_warp_einstieg() {
        let p = projekt(true, true);
        let g = geplant(&p);
        assert!(g.grund.is_none(), "{:?}", g.grund);
        assert!(g.wuensche.is_empty(), "kein Fenster der Originalquelle");
        assert_eq!(g.instanzen.len(), 1);
        let inst = &g.instanzen[0];
        let h = inst.huelle.expect("Hülle");
        let a = crate::schnitt::arrangement::audio_abschnitte(&p, 48_000).unwrap();
        let (anfang, laenge, ein, aus) = a[0].huelle();
        assert_eq!(
            (anfang, h.ab, h.laenge, h.ein, h.aus),
            (0, 0, laenge, ein, aus)
        );
        assert_eq!(h.laenge, 24_000);
        assert_eq!(
            (h.ein.art, h.ein.n, h.aus.art, h.aus.n),
            (
                crate::schnitt::Kurve::SKurve,
                3_000,
                crate::schnitt::Kurve::EqualPower,
                1_500
            )
        );
        let w = inst.eigen.as_ref().expect("eigenes Fenster");
        assert!(!inst.stumm && w.gedehnt);
        assert_eq!(w.dehnung, 1.06);
        assert_eq!(
            (w.kopf, w.erster, w.sichtbar, w.frames),
            (0, 0, 24_000, 24_000)
        );
        // Die Lesestelle des Bounce.
        let (q, schritt) = lesestart(w, 48_000, 48_000);
        assert!((q - 12_720.0).abs() < 1e-6, "{q}");
        assert_eq!(schritt, 1.0);
        // Der Lesebereich schliesst jede Lesestelle ein (12 720 bis 36 719) und den Rand des Lesekopfs.
        let (von, bis) = lesebereich(w, q, schritt, 120_000).unwrap();
        assert!(
            von <= 12_720 && bis > 36_719 && bis <= 36_725,
            "{von}..{bis}"
        );
        // Kontrolle: ohne Warp ein Fenster der Originalquelle über 24 000 Frames ab 12 000 und kein eigenes Fenster.
        let g = geplant(&projekt(true, false));
        assert_eq!(g.wuensche.len(), 1);
        assert_eq!((g.wuensche[0].von, g.wuensche[0].bis), (12_000, 36_000));
        assert!(
            g.instanzen
                .iter()
                .all(|i| i.eigen.is_none() && i.huelle.is_some())
        );
        // Kontrolle: ohne Blende und ohne Mindesthülle keine Instanz.
        let g = geplant(&projekt(false, false));
        assert!(g.instanzen.is_empty());
        assert_eq!(g.wuensche.len(), 1);
    }

    /// Ein ungedehnter eigener Wunsch: Quelle 48 kHz, Quellstart `start_s`, 100 sichtbare Frames ab dem `ClipStart`.
    fn eigen_wunsch(start_s: f64, rate: u32) -> EigenWunsch {
        EigenWunsch {
            source_id: ObjectId("q".into()),
            source: ObjectHandle(0),
            ort: "a.wav".into(),
            rate,
            gedehnt: false,
            dehnung: 1.0,
            lokal: None,
            quelle_start_s: start_s,
            kopf: 0,
            erster: 0,
            sichtbar: 100,
            frames: 100,
        }
    }

    /// Jede Abweichung — ein Frame zu kurz, ein anderer Startframe (Zeitversatz), eine andere Quellrate, gedehnt, ein
    /// Start vor dem sichtbaren Anfang — braucht ein eigenes Fenster.
    #[test]
    fn der_schlichte_weg_nur_wo_er_liest_was_der_bounce_liest() {
        let w = eigen_wunsch(0.25, 48_000);
        assert!(liest_schlicht(&w, 48_000, 12_000, 12_100));
        assert!(
            !liest_schlicht(&w, 48_000, 12_000, 12_099),
            "Fenster kürzer"
        );
        assert!(!liest_schlicht(&w, 48_000, 12_001, 12_200), "anderer Start");
        let versetzt = eigen_wunsch(
            crate::projekt::pegel::quellstart_mit_versatz(0.25, 7.3),
            48_000,
        );
        assert!(
            !liest_schlicht(&versetzt, 48_000, 12_000, 12_100),
            "Versatz"
        );
        assert!(
            !liest_schlicht(&eigen_wunsch(0.25, 44_100), 48_000, 11_025, 20_000),
            "andere Quellrate"
        );
        let mut gedehnt = eigen_wunsch(0.25, 48_000);
        gedehnt.gedehnt = true;
        assert!(!liest_schlicht(&gedehnt, 48_000, 12_000, 12_100), "gedehnt");
        let mut frueh = eigen_wunsch(0.25, 48_000);
        frueh.erster = -1;
        assert!(
            !liest_schlicht(&frueh, 48_000, 12_000, 12_100),
            "vor dem Anfang"
        );
    }

    /// Gleiche Rate: Frame für Frame die Quelle ab `round(q)`. Vor dem Dateianfang (Versatz) Stille, hinter dem
    /// Ende Stille. Kontrollen: Eine Lücke im Gelesenen ist ein Fehler und keine Stille; ein Abbruch bricht ab.
    #[test]
    fn das_eigene_fenster_rechnet_wie_der_bounce_auch_an_den_raendern() {
        let quelle = |i: u64| Some((i as f32 / 1_000.0, -(i as f32) / 2_000.0));
        // Mitten in der Quelle: q = 12 000.
        let w = eigen_wunsch(0.25, 48_000);
        let (q, s) = lesestart(&w, 48_000, 48_000);
        let pcm = rendere_eigen(&w, q, s, 96_000, quelle, &mut || false).unwrap();
        assert_eq!(pcm.len(), 200);
        for j in 0..100 {
            assert_eq!(
                (pcm[j * 2], pcm[j * 2 + 1]),
                quelle(12_000 + j as u64).unwrap()
            );
        }
        // Vor dem Dateianfang (q = −2⁻¹² s · 48 kHz = −11,718 75, exakt): zwölf Frames Stille (Stellen unter 0), dann
        // die Quelle ab Frame 0 (`round(0,281 25)`).
        let w = eigen_wunsch(-(2.0f64.powi(-12)), 48_000);
        let (q, s) = lesestart(&w, 48_000, 48_000);
        assert_eq!(q, -11.718_75);
        let pcm = rendere_eigen(&w, q, s, 96_000, quelle, &mut || false).unwrap();
        for j in 0..100 {
            let soll = if j < 12 {
                (0.0, 0.0)
            } else {
                quelle(j as u64 - 12).unwrap()
            };
            assert_eq!((pcm[j * 2], pcm[j * 2 + 1]), soll, "Frame {j}");
        }
        // Fünfzig Frames vor dem Ende der Quelle: dahinter Stille.
        let w = eigen_wunsch(950.0 / 48_000.0, 48_000);
        let (q, s) = lesestart(&w, 48_000, 48_000);
        let pcm = rendere_eigen(&w, q, s, 1_000, quelle, &mut || false).unwrap();
        assert_eq!((pcm[49 * 2], pcm[50 * 2]), (quelle(999).unwrap().0, 0.0));
        assert!(pcm[100..].iter().all(|x| *x == 0.0));
        // Kontrollen.
        let w = eigen_wunsch(0.25, 48_000);
        let (q, s) = lesestart(&w, 48_000, 48_000);
        assert!(rendere_eigen(&w, q, s, 96_000, |_| None, &mut || false).is_err());
        assert!(rendere_eigen(&w, q, s, 96_000, quelle, &mut || true).is_err());
    }

    #[test]
    fn der_digest_unterscheidet_lage_und_laenge() {
        assert_ne!(digest(0, 10), digest(10, 0));
        assert_ne!(digest(0, 10), digest(0, 11));
        assert_eq!(digest(5, 7), digest(5, 7));
    }

    #[test]
    fn ein_fremder_plan_bekommt_den_vorrat_nicht() {
        let vorrat = || Clipvorrat {
            revision: "r1".into(),
            fenster: Vec::new(),
            instanzen: Vec::new(),
            ungebunden: 0,
            grund: None,
        };
        assert!(vorrat().fuer_plan(Some("r2"), &[]).is_err());
        assert!(vorrat().fuer_plan(None, &[]).is_err());
        assert!(vorrat().fuer_plan(Some("r1"), &[]).is_ok());
    }
}
