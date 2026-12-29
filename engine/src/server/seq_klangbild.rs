//! `GET /seq-klangbild`: wie eine Spur über ihr ganzes Muster klingt, gerechnet, bevor sie erklingt.
//!
//! Die Fahrten legen das Bild unter ihre Kurve. Gerechnet wird mit 48 kHz: Läuft das Gerät mit 96, misst es ein halb so
//! langes Fenster und zeigt zwischen den Teiltönen eines Akkords mehr.
//!
//! Nur, was in dieser Spur zu hören ist: ihre Noten und Fahrten, und von den übrigen Spuren die Anschläge derer, die sie
//! pumpen, ihr Takttor öffnen oder sie abwürgen. Stumm und Solo gelten hier nicht, der Lautstärkeregler auch nicht.

use std::convert::Infallible;
use std::pin::Pin;
use std::sync::Arc;
use std::task::{Context, Poll};

use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body::Frame;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::mpsc;

use super::arrangement_audio::ArrangementAbsicht;
use super::state::AppState;
use crate::audio::SEQ_GRUNDPEGEL;
use crate::audio::abgriff::{Klangspalten, SPALTE_BYTES};
use crate::audio::mustervorhoeren::{
    Abgriff, Abgriffsort, arbeitsbytes_abgriffe, rendere_abgriffe_stream,
};
use crate::decode::GeteilterTrack;
use crate::projekt::effekt_parameter::automationsbereich;
use crate::projekt::geraete::{self, musterklang};
use crate::projekt::planung::{
    PatternPreviewPlan, Renderlaenge, compile_sequencer_render_laenge, geraetebereich,
};
use crate::projekt::{
    AutomationLane, AutomationPoint, EffectKind, MusicalTime, ObjectId, Project, Source, Track,
    TrackContent, mustertempo,
};
use crate::ressourcen::broker::Brokerfehler;
use crate::ressourcen::{Ablehnung, Bedarf, Jobklasse};

const RATE: u32 = 48_000;
/// So viele Spalten je Sekunde: feiner als die Bildpunkte einer Bahn über sechzehn Takte und als die Messbilder im Lauf.
const SPALTEN_JE_S: f64 = 50.0;
const SPALTEN_MIN: f64 = 128.0;
const SPALTEN_MAX: f64 = 1_536.0;
/// So viele Spalten gehen auf einmal hinaus.
const PAKET: usize = 32;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Frage {
    token: String,
    projekt: String,
    /// Die Revision, die der Fragende sieht.
    erwartet: String,
    muster: String,
    spur: String,
    /// Die offene Fassung: Statt dieser Fahrt (ihre Kennung) steht ihr Regler am oberen Anschlag. Ist es die Ecke eines
    /// Tiefpasses, sagt der Abstand zum Bild, was das Filter an jeder Stelle nimmt.
    #[serde(default)]
    offen: Option<String>,
}

fn bedarf(bytes_spitze: u64) -> Bedarf {
    Bedarf {
        // Hinter Ton, Laden und Sichern, und nie zwei zugleich.
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

// ── Was in der Spur zu hören ist ─────────────────────────────────────────

/// Ein Projekt, in dem nur noch diese Spur klingt.
#[derive(Debug)]
struct Ausschnitt {
    projekt: Project,
    deck: Option<u8>,
    laenge: MusicalTime,
    /// Zwei gleiche Marken heißen: dasselbe Bild.
    marke: String,
}

/// Die Gruppe, in der sich Stimmen gegenseitig abwürgen; 0 heißt keine.
fn wuergegruppe(t: &Track) -> u8 {
    match &t.content {
        TrackContent::Instrument { instrument } => instrument.choke_group,
        _ => 0,
    }
}

/// Die Spuren, deren Anschläge man in `spur` hört: die Quelle ihres Pumpens, die ihrer Takttore und die ihrer Würgegruppe.
fn ausloeser(
    p: &Project,
    spur: &Track,
    besitzer: &[ObjectId],
    quelle: Option<&ObjectId>,
) -> Vec<ObjectId> {
    let tore = spur
        .channel
        .effects
        .iter()
        .filter(|e| e.kind == EffectKind::Gate)
        .filter_map(|e| e.parameters.get("sourceTrackId").and_then(Value::as_str));
    let gruppe = wuergegruppe(spur);
    let gewuergt = p
        .tracks
        .iter()
        .filter(|t| gruppe != 0 && wuergegruppe(t) == gruppe)
        .map(|t| t.id.0.as_str());
    let mut ids: Vec<ObjectId> = quelle
        .map(|id| id.0.as_str())
        .into_iter()
        .chain(tore)
        .chain(gewuergt)
        .filter(|id| *id != spur.id.0 && besitzer.iter().any(|b| b.0 == *id))
        .map(|id| ObjectId(id.into()))
        .collect();
    ids.sort();
    ids.dedup();
    ids
}

/// Nimmt aus dem Projekt alles heraus, was in `spur` nicht zu hören ist, und stellt den Regler der Fahrt `offen` ganz auf.
/// `None`: Sie hat in diesem Muster keine Note.
fn ausschnitt(
    p: &Project,
    muster: &ObjectId,
    spur: &ObjectId,
    offen: Option<&ObjectId>,
) -> Result<Option<Ausschnitt>, String> {
    let blatt = p
        .patterns
        .iter()
        .find(|m| &m.id == muster)
        .ok_or("Das Muster gibt es nicht")?;
    if !blatt.notes.iter().any(|n| &n.track_id == spur) {
        return Ok(None);
    }
    let global = p
        .global_sequencer
        .as_ref()
        .filter(|s| Some(&s.id) == blatt.owner_id.as_ref());
    let (deck, besitzer) = match global {
        Some(s) => (None, s.track_ids.clone()),
        None => p
            .decks
            .iter()
            .find(|d| Some(&d.id) == blatt.owner_id.as_ref())
            .map(|d| (Some(d.address), d.track_ids.clone()))
            .ok_or("Das Muster gehört keinem Sequenzer")?,
    };
    let laenge = blatt.length;
    // Summenkette und Clubfilter liegen hinter der Messstelle einer Spur.
    let (mut p, _) = super::seq_stems::ohne_summenwege(p, deck);
    let mut ziel = p
        .tracks
        .iter()
        .find(|t| &t.id == spur)
        .cloned()
        .ok_or("Die Spur gibt es nicht")?;
    ziel.enabled = true;
    ziel.channel.mute = false;
    let zustand = match deck {
        None => p.global_sequencer.as_mut().map(|s| &mut s.state),
        Some(adresse) => p
            .decks
            .iter_mut()
            .find(|d| d.address == adresse)
            .and_then(|d| d.sequencer.as_mut()),
    }
    .ok_or("Der Sequenzer fehlt")?;
    zustand.playing_pattern_id = muster.clone();
    zustand.chain_enabled = false;
    zustand.gain_db = 0.0;
    let mut pumpt = None;
    if let Some(mix) = &mut zustand.mix {
        // Von den Bussen bleibt der Ducker. Rückwege und Summenkette liegen hinter der Messstelle.
        mix.regler.retain(|kennung, _| kennung.starts_with("duck."));
        mix.duck_return_db = 0.0;
        mix.summe = Default::default();
        mix.spuren.retain(|id, _| *id == spur.0);
        let tiefe = mix.spuren.get_mut(&spur.0).map_or(0.0, |zug| {
            (zug.raum, zug.delay, zug.glanz) = (0.0, 0.0, 0.0);
            (zug.fuehrt, zug.vorbei) = (false, None);
            zug.duck_db
        });
        if tiefe <= 0.0 {
            mix.duck_quelle = None;
        }
        pumpt = mix.duck_quelle.clone();
    }
    let takt = (
        mustertempo::von(zustand, blatt),
        zustand.groove.clone(),
        zustand.mix.clone(),
    );
    let mit = ausloeser(&p, &ziel, &besitzer, pumpt.as_ref());

    ziel.channel.solo = false;
    for t in &mut p.tracks {
        t.channel.solo = false;
        if t.id == ziel.id {
            *t = ziel.clone();
        }
    }
    let Project {
        patterns,
        automation,
        ..
    } = &mut p;
    let blatt = patterns
        .iter_mut()
        .find(|m| &m.id == muster)
        .ok_or("Das Muster gibt es nicht")?;
    blatt
        .notes
        .retain(|n| &n.track_id == spur || mit.contains(&n.track_id));
    // Die Fahrten der übrigen Spuren schweigen, bleiben aber an ihrem Muster: Eine Bahn ohne Muster muss ihr Ziel im Projekt
    // für sich allein haben, und die eines eingefrorenen Musters steht dort schon.
    for bahn in automation.iter_mut() {
        if &bahn.target_id != spur && blatt.automation_ids.contains(&bahn.id) {
            bahn.enabled = false;
        }
    }
    if let Some(offen) = offen {
        let bahn = automation
            .iter_mut()
            .find(|b| {
                &b.id == offen && &b.target_id == spur && blatt.automation_ids.contains(offen)
            })
            .ok_or("Diese Fahrt gibt es an der Spur nicht")?;
        let effekt = |id: &ObjectId| ziel.channel.effects.iter().find(|e| &e.id == id);
        let (_, oben) = match &bahn.effect_id {
            None => geraetebereich(&ziel, &bahn.parameter),
            Some(id) => effekt(id).and_then(|e| automationsbereich(e.kind, &bahn.parameter)),
        }
        .ok_or("Der Regler dieser Fahrt hat keinen oberen Anschlag")?;
        bahn.enabled = true;
        bahn.rhythmus = None;
        bahn.points = vec![AutomationPoint {
            id: ObjectId(format!("{}:offen", bahn.id.0)),
            at: MusicalTime::ZERO,
            value: oben,
            curve: "linear".into(),
        }];
    }

    let marke = marke(&p, muster, &ziel, &mit, &takt)?;
    Ok(Some(Ausschnitt {
        projekt: p,
        deck,
        laenge,
        marke,
    }))
}

/// Die Marke eines Ausschnitts: alles, wovon sein Klang abhängt, als Prüfsumme. Namen und Farben gehören nicht dazu und
/// auch nicht der Klang der Auslöser: Von ihnen zählt nur der Anschlag.
fn marke(
    p: &Project,
    muster: &ObjectId,
    ziel: &Track,
    mit: &[ObjectId],
    takt: &impl serde::Serialize,
) -> Result<String, String> {
    let blatt = p
        .patterns
        .iter()
        .find(|m| &m.id == muster)
        .ok_or("Das Muster gibt es nicht")?;
    let bahnen: Vec<&AutomationLane> = p
        .automation
        .iter()
        .filter(|b| b.target_id == ziel.id && blatt.automation_ids.contains(&b.id))
        .collect();
    let quellen: Vec<&Source> = match &ziel.content {
        TrackContent::Instrument { instrument } => p
            .sources
            .iter()
            .filter(|s| Some(&s.id) == instrument.sample_source_id.as_ref())
            .collect(),
        _ => Vec::new(),
    };
    let schlagen: Vec<(&ObjectId, bool)> = p
        .tracks
        .iter()
        .filter(|t| mit.contains(&t.id))
        .map(|t| (&t.id, t.enabled))
        .collect();
    // Gerät und Saat der Spur, und was ihr Klang in diesem Muster anders macht.
    let geraet = geraete::lesen(p)?.and_then(|g| {
        g.liste
            .into_iter()
            .find(|g| g.rollen.iter().any(|r| r.spur == ziel.id))
    });
    let eigen = musterklang::lesen(p)?.and_then(|mut k| k.muster.remove(&muster.0));
    let eigen: Vec<_> = eigen
        .iter()
        .flat_map(|k| k.geraete.values())
        .filter_map(|g| g.spuren.get(&ziel.id.0))
        .collect();
    let mut ziel = ziel.clone();
    ziel.name.clear();
    (ziel.color, ziel.height) = (0, 0.0);
    let text = serde_json::to_vec(&(
        (muster, blatt.length, &blatt.groove, &blatt.notes),
        (&ziel, quellen, bahnen, schlagen),
        (takt, geraet, eigen),
    ))
    .map_err(|e| e.to_string())?;
    Ok(crate::projekt::ablage::revision_bytes(&text))
}

// ── Rechnen ──────────────────────────────────────────────────────────────

/// Ein bestelltes Bild: geprüft, übersetzt und noch nicht gerechnet.
struct Bildauftrag {
    projekt: Project,
    plan: PatternPreviewPlan,
    bytes: u64,
    /// Der Platz der Spur im Plan.
    platz: usize,
    spalten: u32,
    marke: String,
    /// Länge und Kopf, wie sie vor den Spalten stehen.
    kopf: Vec<u8>,
}

fn spaltenzahl(frames: u64) -> u32 {
    (frames as f64 / f64::from(RATE) * SPALTEN_JE_S)
        .round()
        .clamp(SPALTEN_MIN, SPALTEN_MAX) as u32
}

fn bildauftrag(a: Ausschnitt, muster: &str, spur: &ObjectId) -> Result<Bildauftrag, String> {
    let plan =
        compile_sequencer_render_laenge(&a.projekt, a.deck, Renderlaenge::Durchlaeufe(1), RATE)
            .map_err(|e| e.to_string())?;
    let platz = plan
        .tracks
        .iter()
        .position(|t| &t.id == spur)
        .ok_or("Die Spur fehlt im Plan")?;
    let spalten = spaltenzahl(plan.frames);
    let text = json!({
        "muster": muster,
        "spur": spur,
        "marke": a.marke,
        "spalten": spalten,
        "ticks": a.laenge.tick,
        "frames": plan.frames,
    })
    .to_string();
    let mut kopf = Vec::with_capacity(4 + text.len() + PAKET * SPALTE_BYTES);
    kopf.extend_from_slice(&(text.len() as u32).to_le_bytes());
    kopf.extend_from_slice(text.as_bytes());
    Ok(Bildauftrag {
        bytes: arbeitsbytes_abgriffe(&plan, 1)?,
        projekt: a.projekt,
        plan,
        platz,
        spalten,
        marke: a.marke,
        kopf,
    })
}

/// Rechnet das Bild und gibt es paketweise an `sende`: erst den Kopf, dann Spalte um Spalte.
fn rechne(
    auftrag: Bildauftrag,
    samples: &[(ObjectId, GeteilterTrack)],
    abbruch: &mut dyn FnMut() -> bool,
    sende: &mut dyn FnMut(Vec<u8>) -> Result<(), String>,
) -> Result<(), String> {
    let Bildauftrag {
        plan,
        platz,
        spalten,
        kopf: mut paket,
        ..
    } = auftrag;
    let mut werk = Klangspalten::neu(RATE, plan.frames, spalten);
    // Gemessen wird im Lauf vor dem Grundpegel des Sequenzers; der Abgriff liegt dahinter.
    let abgriff = Abgriff {
        glieder: vec![(platz, 1.0 / SEQ_GRUNDPEGEL)],
        trocken: false,
    };
    let mut gesendet = 0;
    rendere_abgriffe_stream(
        plan,
        samples,
        vec![abgriff],
        Abgriffsort::Mixer,
        0,
        abbruch,
        &mut |stueck| {
            for ton in stueck {
                werk.nimm(ton, &mut paket);
            }
            let fertig = werk.fertig();
            if fertig > gesendet && (fertig == spalten || (fertig - gesendet) as usize >= PAKET) {
                gesendet = fertig;
                sende(std::mem::take(&mut paket))?;
            }
            Ok(())
        },
    )
}

// ── Die Route ────────────────────────────────────────────────────────────

enum Vorbereitet {
    AndereRevision,
    KeineNote,
    Bekannt(String),
    Rechnen(Box<Bildauftrag>),
}

fn vorbereiten(frage: &Frage, bekannt: &[String]) -> Result<Vorbereitet, String> {
    let ordner = super::projekte::ordner();
    let stand = super::projekte::lies_kanonisch_in(&ordner, &frage.projekt)?
        .ok_or("Das Projekt gibt es nicht")?;
    if stand.revision != frage.erwartet {
        return Ok(Vorbereitet::AndereRevision);
    }
    let spur = ObjectId(frage.spur.clone());
    let muster = ObjectId(frage.muster.clone());
    let offen = frage.offen.clone().map(ObjectId);
    let Some(a) = ausschnitt(&stand.projekt, &muster, &spur, offen.as_ref())? else {
        return Ok(Vorbereitet::KeineNote);
    };
    if bekannt.contains(&a.marke) {
        return Ok(Vorbereitet::Bekannt(a.marke));
    }
    bildauftrag(a, &frage.muster, &spur).map(|b| Vorbereitet::Rechnen(Box::new(b)))
}

/// Die Bilder, die der Fragende schon hat.
fn bekannte_marken(koepfe: &HeaderMap) -> Vec<String> {
    koepfe
        .get_all(header::IF_NONE_MATCH)
        .iter()
        .filter_map(|wert| wert.to_str().ok())
        .flat_map(|liste| liste.split(','))
        .map(|marke| marke.trim().trim_matches('"').to_owned())
        .collect()
}

/// 503 lädt zum Wiederholen ein und gilt darum nur dem, was von selbst vergeht.
fn absage(fehler: Brokerfehler) -> Response {
    let (status, satz) = match &fehler {
        Brokerfehler::Arbeit(satz) => (StatusCode::UNPROCESSABLE_ENTITY, satz.to_string()),
        Brokerfehler::Abgewiesen(Ablehnung::EinzelauftragZuGross) => (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Die Spur braucht dafür zu viel Speicher".into(),
        ),
        Brokerfehler::Abgewiesen(_)
        | Brokerfehler::Abgebrochen
        | Brokerfehler::Ueberholt
        | Brokerfehler::QuelleBelegt => (StatusCode::SERVICE_UNAVAILABLE, fehler.to_string()),
        _ => (StatusCode::INTERNAL_SERVER_ERROR, fehler.to_string()),
    };
    (status, satz).into_response()
}

/// Kopfzeilen eines Bildes: seine Marke, und dass kein Zwischenspeicher es behält; das tut die Oberfläche selbst.
fn koepfe(marke: &str) -> [(header::HeaderName, String); 2] {
    [
        (header::ETAG, format!("\"{marke}\"")),
        (header::CACHE_CONTROL, "no-store".into()),
    ]
}

pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(frage): Query<Frage>,
    kopf: HeaderMap,
) -> Response {
    if !state.token_stimmt(&frage.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    if !super::projekte::name_erlaubt(&frage.projekt) {
        return (StatusCode::BAD_REQUEST, "Der Projektname ist ungültig").into_response();
    }
    let bekannt = bekannte_marken(&kopf);
    let vorbereitet = state
        .ressourcen()
        .ausfuehren(bedarf(64 * 1024 * 1024), move |_| {
            vorbereiten(&frage, &bekannt)
        })
        .await;
    match vorbereitet {
        Err(e) => absage(e),
        Ok(Vorbereitet::AndereRevision) => (
            StatusCode::CONFLICT,
            "Das Projekt ist inzwischen ein anderes",
        )
            .into_response(),
        Ok(Vorbereitet::KeineNote) => StatusCode::NO_CONTENT.into_response(),
        Ok(Vorbereitet::Bekannt(marke)) => {
            (StatusCode::NOT_MODIFIED, koepfe(&marke)).into_response()
        }
        Ok(Vorbereitet::Rechnen(auftrag)) => sende(state, *auftrag).await,
    }
}

/// Lädt, was die Spuren des Bildes an Aufnahmen brauchen, rechnet es und schickt es, während es entsteht.
async fn sende(state: Arc<AppState>, auftrag: Bildauftrag) -> Response {
    let koepfe = koepfe(&auftrag.marke);
    let (aus, mut ein) = mpsc::channel::<Bytes>(auftrag.spalten as usize / PAKET + 2);
    let absicht = ArrangementAbsicht {
        klasse: Jobklasse::Analyse,
        bereich: format!("seq-klangbild:{}", auftrag.marke),
        generation: 1,
        rate: RATE,
        quell_bereich: None,
        abbruch: Arc::new({
            // Schwach: Ein Lader hält den Strom nicht offen, wenn alles gerechnet ist.
            let aus = aus.downgrade();
            move || aus.upgrade().is_none_or(|aus| aus.is_closed())
        }),
    };
    let arbeit = tokio::spawn(async move {
        let mut samples = Vec::new();
        for (i, t) in auftrag.plan.tracks.iter().enumerate() {
            if matches!(&t.content, TrackContent::Instrument { instrument } if instrument.sample_source_id.is_some())
            {
                let ton = super::mustervorhoeren::sample_mit_absicht(
                    &state,
                    &auftrag.projekt,
                    t,
                    &absicht,
                    i,
                )
                .await
                .map_err(|e| Brokerfehler::Arbeit(e.into()))?;
                samples.push((t.id.clone(), ton));
            }
        }
        let bytes = super::sampler_worker::arbeitsbytes(&samples, RATE, auftrag.bytes)
            .map_err(|e| Brokerfehler::Arbeit(e.into()))?;
        state
            .ressourcen()
            .ausfuehren(bedarf(bytes), move |schein| {
                let mut abbruch = || schein.soll_abbrechen() || aus.is_closed();
                let samples = super::sampler_worker::vorbereiten(&samples, RATE, &mut abbruch)?;
                rechne(auftrag, &samples, &mut abbruch, &mut |paket| {
                    aus.blocking_send(paket.into())
                        .map_err(|_| "Niemand wartet mehr auf das Bild".to_string())
                })
            })
            .await
    });
    // Geantwortet wird mit dem ersten Paket.
    let Some(erstes) = ein.recv().await else {
        return absage(match arbeit.await {
            Ok(Err(e)) => e,
            Ok(Ok(())) | Err(_) => Brokerfehler::ErgebniskanalGeschlossen,
        });
    };
    let strom = Strom {
        erstes: Some(erstes),
        rest: ein,
    };
    (
        koepfe,
        [(header::CONTENT_TYPE, "application/octet-stream")],
        Body::new(strom),
    )
        .into_response()
}

/// Der Körper der Antwort: Das erste Paket ist da, die übrigen kommen, wie sie gerechnet werden.
struct Strom {
    erstes: Option<Bytes>,
    rest: mpsc::Receiver<Bytes>,
}

impl HttpBody for Strom {
    type Data = Bytes;
    type Error = Infallible;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<Result<Frame<Bytes>, Infallible>>> {
        if let Some(paket) = self.erstes.take() {
            return Poll::Ready(Some(Ok(Frame::data(paket))));
        }
        self.rest
            .poll_recv(cx)
            .map(|paket| paket.map(|p| Ok(Frame::data(p))))
    }
}

/// Kopf und Spalten eines Bildes, ohne Haushalt und Netz. `None`: keine Note.
#[cfg(test)]
pub(super) fn bild_fuer_test(
    p: &Project,
    muster: &ObjectId,
    spur: &ObjectId,
    offen: Option<&ObjectId>,
) -> Option<(Value, Vec<u8>)> {
    let auftrag = bildauftrag(
        ausschnitt(p, muster, spur, offen).unwrap()?,
        &muster.0,
        spur,
    );
    let mut bytes = Vec::new();
    rechne(auftrag.unwrap(), &[], &mut || false, &mut |paket| {
        bytes.extend(paket);
        Ok(())
    })
    .unwrap();
    Some(zerlege(&bytes))
}

/// Ein Bild, wie die Oberfläche es liest: Kopf und Spalten.
#[cfg(test)]
fn zerlege(bytes: &[u8]) -> (Value, Vec<u8>) {
    let (laenge, rest) = bytes.split_at(4);
    let laenge = u32::from_le_bytes([laenge[0], laenge[1], laenge[2], laenge[3]]) as usize;
    let (kopf, spalten) = rest.split_at(laenge);
    (serde_json::from_slice(kopf).unwrap(), spalten.to_vec())
}

#[cfg(test)]
#[path = "seq_klangbild_tests.rs"]
mod tests;
