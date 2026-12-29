//! Gemeinsamer Projektkontext im Steuerpfad.

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use super::state::AppState;
use crate::commands::Seqadresse;
use crate::deck::DeckId;
use crate::projekt::Project;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Sicht {
    pub sitzung: u32,
    pub folge: u64,
    pub adresse: String,
    pub sichtbar: bool,
    pub projekt: Option<String>,
    pub revision: Option<String>,
    pub muster: Option<String>,
    pub spur: Option<String>,
    pub entwurf: bool,
    /// Kennwort der Sperre, die den Musterbereich gerade hält (`seq-sperre.js`, etwa
    /// `getrennt`, `ohneAudio`, `entwurf`), sonst fehlt es.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sperrgrund: Option<String>,
    /// Welcher Arbeitsbereich die Fläche hat (`body.dataset.arbeitsbereich`: `sequenzer`, `pult`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub arbeitsbereich: Option<String>,
    /// Ladezustand des Sequenzerprojekts: `ohneProjekt`, `laedt`, `nachladen`, `arbeitet`, `bereit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ladezustand: Option<String>,
    /// Die im Raster gewählten Takte des gezeigten Musters; ohne Wahl fehlt das Feld.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub takte: Option<Taktwahl>,
}

/// Ein Stück Zeit im Muster, vom ersten Tick bis vor den letzten.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Taktwahl {
    pub von_tick: i64,
    pub bis_tick: i64,
}

impl Taktwahl {
    fn gilt(self) -> bool {
        (0..self.bis_tick).contains(&self.von_tick) && self.bis_tick <= 1 << 53
    }
}

/// Ein Kennwort der Oberfläche: kurz, ASCII, ohne Leerzeichen — nie ein Satz, nie ein Pfad.
fn kennwort(wort: &Option<String>) -> bool {
    wort.as_ref().is_none_or(|w| {
        !w.is_empty()
            && w.len() <= 40
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    })
}

struct Meldung {
    sicht: Sicht,
    zeit: Instant,
}

struct Plan {
    stream: u64,
    epoche: u32,
    revision: Option<String>,
    projekt: Arc<Project>,
}

#[derive(Default)]
struct Bestand {
    fenster: BTreeMap<u32, Option<Meldung>>,
    plaene: BTreeMap<u8, Plan>,
}

#[derive(Default)]
pub(super) struct Register(Mutex<Bestand>);

pub(super) struct Sitzung<'a>(&'a Register, u32);

impl Drop for Sitzung<'_> {
    fn drop(&mut self) {
        self.0.abmelden(self.1);
    }
}

impl Register {
    pub(super) fn sitzung(&self, sitzung: u32) -> Sitzung<'_> {
        self.anmelden(sitzung);
        Sitzung(self, sitzung)
    }
    pub(super) fn anmelden(&self, sitzung: u32) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .fenster
            .insert(sitzung, None);
    }

    pub(super) fn abmelden(&self, sitzung: u32) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .fenster
            .remove(&sitzung);
    }

    fn melden(&self, sicht: Sicht) -> Result<(), String> {
        if sicht.folge == 0
            || adresse(&sicht.adresse).is_none()
            || sicht
                .projekt
                .as_ref()
                .is_some_and(|p| !super::projekte::name_erlaubt(p))
            || [&sicht.revision, &sicht.muster, &sicht.spur]
                .iter()
                .any(|s| s.as_ref().is_some_and(|s| s.len() > 256))
            || ![&sicht.sperrgrund, &sicht.arbeitsbereich, &sicht.ladezustand]
                .into_iter()
                .all(kennwort)
            || sicht.takte.is_some_and(|takte| !takte.gilt())
        {
            return Err("Ungültiger UI-Kontext".into());
        }
        let mut b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let ziel = b
            .fenster
            .get_mut(&sicht.sitzung)
            .ok_or("UI-Sitzung ist nicht verbunden")?;
        if ziel.as_ref().is_some_and(|m| m.sicht.folge >= sicht.folge) {
            return Err("Ältere UI-Kontextmeldung verworfen".into());
        }
        *ziel = Some(Meldung {
            sicht,
            zeit: Instant::now(),
        });
        Ok(())
    }

    fn sichten(&self) -> Vec<Value> {
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        b.fenster
            .values()
            .flatten()
            .map(|m| {
                let mut v = serde_json::to_value(&m.sicht).unwrap_or(Value::Null);
                v["frisch"] = json!(m.zeit.elapsed() < Duration::from_secs(10));
                v
            })
            .collect()
    }

    /// Das verbundene Fenster, in dem `projekt` offen ist: das mit der gewünschten Nummer, sonst das, das man sieht,
    /// davon das jüngste. `nicht` ist die Sitzung, die fragt.
    pub(super) fn fenster_mit(
        &self,
        projekt: &str,
        gewuenscht: Option<u32>,
        nicht: u32,
    ) -> Option<u32> {
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let offen: Vec<(bool, Instant, u32)> = b
            .fenster
            .iter()
            .filter_map(|(nummer, m)| Some((*nummer, m.as_ref()?)))
            .filter(|(nummer, m)| *nummer != nicht && m.sicht.projekt.as_deref() == Some(projekt))
            .map(|(nummer, m)| (m.sicht.sichtbar, m.zeit, nummer))
            .collect();
        gewuenscht
            .filter(|n| offen.iter().any(|(_, _, nummer)| nummer == n))
            .or_else(|| offen.into_iter().max().map(|(_, _, nummer)| nummer))
    }

    pub(super) fn plan(
        &self,
        adresse: u8,
        stream: u64,
        epoche: u32,
        revision: Option<String>,
        projekt: Arc<Project>,
    ) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .plaene
            .insert(
                adresse,
                Plan {
                    stream,
                    epoche,
                    revision,
                    projekt,
                },
            );
    }

    pub(super) fn gespielt(&self, adresse: u8) -> Option<Arc<Project>> {
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        b.plaene.get(&adresse).map(|p| Arc::clone(&p.projekt))
    }

    pub(super) fn quelle(&self, adresse: u8, bindung: &Value) -> Option<Arc<Project>> {
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let p = b.plaene.get(&adresse)?;
        (bindung["aktiv"] == true
            && bindung["streamEpoche"].as_u64() == Some(p.stream)
            && bindung["zeitlinienEpoche"].as_u64() == Some(u64::from(p.epoche))
            && bindung["revision"].as_str() == p.revision.as_deref())
        .then(|| Arc::clone(&p.projekt))
    }
}

pub(super) fn adresse(text: &str) -> Option<Seqadresse> {
    if text == "global" {
        Some(Seqadresse::Global)
    } else {
        DeckId::von_kurz(text).map(Seqadresse::Deck)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Anfrage {
    #[serde(default)]
    token: String,
    projekt: Option<String>,
    seq_deck: Option<String>,
    #[serde(default)]
    mit_snapshot: bool,
    /// Nur, welches Fenster was offen hat und was klingt: ohne Projekt und Klang zu lesen, darum sofort da.
    #[serde(default)]
    nur_fenster: bool,
}

pub(super) async fn melden(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
    axum::Json(sicht): axum::Json<Sicht>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    match state.seq_kontext.melden(sicht) {
        Ok(()) => StatusCode::NO_CONTENT.into_response(),
        Err(e) => (StatusCode::CONFLICT, e).into_response(),
    }
}

pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Some(seq) = adresse(a.seq_deck.as_deref().unwrap_or("global")) else {
        return (StatusCode::BAD_REQUEST, "seqDeck ist global oder a bis p").into_response();
    };
    if a.projekt
        .as_ref()
        .is_some_and(|p| !super::projekte::name_erlaubt(p))
    {
        return StatusCode::BAD_REQUEST.into_response();
    }
    if a.nur_fenster {
        let v = json!({"schema":SCHEMA,"adresse":wort(seq),"nurFenster":true,
            "live":{"bindung":bindung(&state, seq)},"ui":state.seq_kontext.sichten()});
        return ([(header::CACHE_CONTROL, "no-store")], axum::Json(v)).into_response();
    }
    let zustand = Arc::clone(&state);
    let bedarf = crate::ressourcen::Bedarf {
        klasse: crate::ressourcen::Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: 192 * 1024 * 1024,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    };
    match state
        .ressourcen()
        .ausfuehren(bedarf, move |schein| {
            if schein.soll_abbrechen() {
                return Err("Kontextlesen abgebrochen".to_string());
            }
            schnappschuss(&zustand, seq, a.projekt.as_deref(), a.mit_snapshot)
        })
        .await
    {
        Ok(v) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(v)).into_response(),
        Err(e) => (StatusCode::CONFLICT, e.to_string()).into_response(),
    }
}

const SCHEMA: &str = "hades-projekt-kontext-v1";

fn wort(seq: Seqadresse) -> String {
    match seq {
        Seqadresse::Global => "global".to_string(),
        Seqadresse::Deck(d) => d.kurz().to_string(),
    }
}

fn bindung(state: &AppState, seq: Seqadresse) -> Value {
    let stand = state.seq_zeitlinien_abonnieren();
    let index = match seq {
        Seqadresse::Global => 0,
        Seqadresse::Deck(d) => d.index() + 1,
    };
    let meldungen = stand.borrow();
    serde_json::to_value(&meldungen[index]).unwrap_or(Value::Null)
}

/// Fingerabdruck ausschließlich des auslesbaren Live-Klangs einschließlich Routing und Tempo. Der Hörpegel zählt nicht dazu:
/// Wer leiser dreht, ändert das Stück nicht.
fn klang_revision(projekt: &Project) -> Result<String, String> {
    let v = serde_json::to_value(projekt).map_err(|e| e.to_string())?;
    let state = v.pointer("/globalSequencer/state").or_else(|| {
        v["decks"]
            .as_array()?
            .iter()
            .find_map(|d| d.get("sequencer").filter(|s| s.is_object()))
    });
    let klang = json!({"tracks":v["tracks"],"sources":v["sources"],
        "kanalzug":v.pointer("/extensions/seqArbeitsplatz/kanalzug"),
        "bpm":state.and_then(|s| s.get("tempoBpm")),
        "groove":state.and_then(|s| s.get("groove"))});
    Ok(crate::projekt::ablage::revision_bytes(
        klang.to_string().as_bytes(),
    ))
}

fn abgleich(ui: &Value, name: Option<&str>, revision: Option<&str>, live: &Value) -> Value {
    let mut gruende = Vec::new();
    if ui["frisch"] != true {
        gruende.push("uiVeraltet");
    }
    if ui["projekt"].as_str() != name {
        gruende.push("anderesProjekt");
    }
    if ui["revision"].as_str() != revision {
        gruende.push("andereQuellrevision");
    }
    if live["aktiv"] == true {
        if ui["projekt"] != live["projekt"] {
            gruende.push("anderesLiveprojekt");
        }
        if ui["revision"] != live["revision"] {
            gruende.push("andereSpielrevision");
        }
        if live["muster"].is_string() && ui["muster"] != live["muster"] {
            gruende.push("anderesSpielmuster");
        }
    }
    if ui["entwurf"] == true {
        gruende.push("lokalerEntwurf");
    }
    json!({"sitzung":ui["sitzung"],"status":if gruende.is_empty(){"gleich"}else{"abweichung"},"gruende":gruende})
}

fn schnappschuss(
    state: &AppState,
    seq: Seqadresse,
    name: Option<&str>,
    mit_snapshot: bool,
) -> Result<Value, String> {
    let live = bindung(state, seq);
    let name = name.or_else(|| live["projekt"].as_str());
    let quelle = name
        .map(|n| super::projekte::lies_kanonisch_in(&super::projekte::ordner(), n))
        .transpose()?
        .flatten();
    let revision = quelle.as_ref().map(|q| q.revision.as_str());
    // Dazu, aus welchem Projekt der Klang stammt.
    let (snapshot, herkunft) =
        super::seq_projekt::projekt_und_herkunft_aus_spiegel(state, seq, "Kontext", "kontext")?;
    let klang = klang_revision(&snapshot)?;
    let nummer = match seq {
        Seqadresse::Global => 255,
        Seqadresse::Deck(d) => d.index() as u8,
    };
    let gespielt = state.seq_kontext.quelle(nummer, &live);
    let raster = state.status().and_then(|s| {
        let r = match seq {
            Seqadresse::Global => Some(s.sequenzer),
            Seqadresse::Deck(d) => s.decks[d.index()].sequenzer.clone(),
        }?;
        Some(json!({"laeuft":r.laeuft,"klingt":r.klingt,"bpm":r.bpm}))
    });
    let ui = state.seq_kontext.sichten();
    let text = wort(seq);
    let passend: Vec<_> = ui
        .iter()
        .filter(|u| u["adresse"] == text && u["sichtbar"] == true)
        .collect();
    let abgleich: Vec<_> = passend
        .iter()
        .map(|u| abgleich(u, name, revision, &live))
        .collect();
    // Kein atomarer Dateisystem-/Audiogriff: Jede Änderung während des Lesens wird ausdrücklich gemeldet.
    let revision_nachher = name.and_then(|n| {
        super::projekte::lies_mit_revision_in(&super::projekte::ordner(), n).map(|(_, r)| r)
    });
    let (klang_nachher, herkunft_nachher) =
        super::seq_projekt::projekt_und_herkunft_aus_spiegel(state, seq, "Kontext", "kontext")?;
    let stabil = bindung(state, seq) == live
        && state.seq_kontext.sichten() == ui
        && revision_nachher.as_deref() == revision
        && herkunft_nachher == herkunft
        && klang_revision(&klang_nachher)? == klang;
    let mut aus = json!({"schema":SCHEMA,"adresse":text,"stabil":stabil,
        "quelle":{"projekt":name,"revision":revision,"editRevision":quelle.as_ref().map(|q| q.projekt.edit_revision)},
        "klangHerkunft":super::seq_projekt::herkunft_feld(herkunft),
        "live":{"bindung":live,"klangRevision":klang,"raster":raster,
            "rasterBearbeitet":state.seq(seq).seq_platz(),
            "gespielteQuelleVerfuegbar":gespielt.is_some()},
        "ui":ui,"abgleich":abgleich,"uiStatus":if passend.is_empty(){"unbekannt"}else if abgleich.iter().all(|a| a["status"]=="gleich"){"gleich"}else{"abweichung"},
        "jobs":state.exporte().stand()});
    if mit_snapshot {
        aus["quellprojekt"] = quelle
            .map(|q| serde_json::to_value(q.projekt))
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(Value::Null);
        aus["snapshot"] = serde_json::to_value(snapshot).map_err(|e| e.to_string())?;
        aus["gespieltesProjekt"] = gespielt
            .map(|p| serde_json::to_value(&*p))
            .transpose()
            .map_err(|e| e.to_string())?
            .unwrap_or(Value::Null);
    }
    Ok(aus)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ui_muss_verbunden_sein_und_alte_meldungen_werden_nicht_uebernommen() {
        let r = Register::default();
        let sicht = Sicht {
            sitzung: 7,
            folge: 1,
            adresse: "global".into(),
            sichtbar: true,
            projekt: Some("Set".into()),
            revision: Some("r1".into()),
            muster: Some("m1".into()),
            spur: Some("s1".into()),
            entwurf: false,
            sperrgrund: None,
            arbeitsbereich: None,
            ladezustand: None,
            takte: None,
        };
        assert!(r.melden(sicht.clone()).is_err());
        r.anmelden(7);
        r.melden(sicht.clone()).unwrap();
        assert!(r.melden(sicht).is_err());
        assert_eq!(r.sichten()[0]["spur"], "s1");
        r.abmelden(7);
        assert!(r.sichten().is_empty());
    }

    /// Sperrgrund, Arbeitsbereich und Ladezustand kommen additiv mit — eine alte Oberfläche
    /// ohne sie bleibt gültig, ein Satz oder Pfad statt eines Kennworts nicht.
    #[test]
    fn agentensicht_meldet_sperre_arbeitsbereich_und_ladezustand() {
        let r = Register::default();
        r.anmelden(9);
        let alt: Sicht = serde_json::from_value(json!({"sitzung":9,"folge":1,"adresse":"global",
            "sichtbar":true,"projekt":null,"revision":null,"muster":null,"spur":null,"entwurf":false}))
        .unwrap();
        r.melden(alt).unwrap();
        assert!(r.sichten()[0].get("sperrgrund").is_none());
        let neu: Sicht = serde_json::from_value(json!({"sitzung":9,"folge":2,"adresse":"b",
            "sichtbar":true,"projekt":"Set","revision":"r1","muster":"m1","spur":null,"entwurf":true,
            "sperrgrund":"ohneAudio","arbeitsbereich":"sequenzer","ladezustand":"bereit"}))
        .unwrap();
        r.melden(neu.clone()).unwrap();
        let s = &r.sichten()[0];
        assert_eq!(s["sperrgrund"], "ohneAudio");
        assert_eq!(s["arbeitsbereich"], "sequenzer");
        assert_eq!(s["ladezustand"], "bereit");
        let mut satz = neu;
        satz.folge = 3;
        satz.sperrgrund = Some("Die Engine ist weg".into());
        assert!(r.melden(satz).is_err(), "ein Satz ist kein Kennwort");
    }

    fn sicht(sitzung: u32, folge: u64, projekt: &str, sichtbar: bool) -> Sicht {
        serde_json::from_value(
            json!({"sitzung":sitzung,"folge":folge,"adresse":"global","sichtbar":sichtbar,
            "projekt":projekt,"revision":"r1","muster":"m1","spur":null,"entwurf":false}),
        )
        .unwrap()
    }

    /// Die gewählten Takte kommen additiv mit, und eine Wahl ohne Länge ist keine.
    #[test]
    fn gewaehlte_takte_stehen_in_der_sicht_und_brauchen_eine_laenge() {
        let r = Register::default();
        r.anmelden(3);
        r.melden(sicht(3, 1, "Set", true)).unwrap();
        assert!(r.sichten()[0].get("takte").is_none(), "ohne Wahl kein Feld");
        let mut mit = sicht(3, 2, "Set", true);
        mit.takte = Some(Taktwahl {
            von_tick: 30_720,
            bis_tick: 46_080,
        });
        r.melden(mit.clone()).unwrap();
        assert_eq!(
            r.sichten()[0]["takte"],
            json!({"vonTick":30_720,"bisTick":46_080})
        );
        for (von_tick, bis_tick) in [(3840, 3840), (7680, 3840), (-1, 3840)] {
            mit.folge += 1;
            mit.takte = Some(Taktwahl { von_tick, bis_tick });
            assert!(r.melden(mit.clone()).is_err(), "{von_tick} bis {bis_tick}");
        }
    }

    /// Wessen Strg + Z einen Schritt zurücknimmt: das gewünschte Fenster, sonst das sichtbare, sonst irgendeines, in dem das
    /// Stück offen ist — nie das eines anderen Stücks und nie der Fragende selbst.
    #[test]
    fn fenster_mit_einem_projekt_wird_gefunden_solange_es_verbunden_ist() {
        let r = Register::default();
        for (nummer, projekt, sichtbar) in [
            (4, "Set", false),
            (5, "Set", true),
            (6, "Anderes", true),
            (7, "Set", false),
        ] {
            r.anmelden(nummer);
            r.melden(sicht(nummer, 1, projekt, sichtbar)).unwrap();
        }
        r.anmelden(8);
        assert_eq!(r.fenster_mit("Set", None, 99), Some(5), "das sichtbare");
        assert_eq!(r.fenster_mit("Set", Some(4), 99), Some(4), "das gewünschte");
        for fremd in [6, 8, 42] {
            assert_eq!(r.fenster_mit("Set", Some(fremd), 99), Some(5), "{fremd}");
        }
        assert_eq!(r.fenster_mit("Set", Some(5), 5), Some(7), "nie er selbst");
        assert_eq!(r.fenster_mit("Fehlt", None, 99), None);
        r.abmelden(5);
        assert_eq!(r.fenster_mit("Set", None, 99), Some(7), "das jüngere");
    }

    #[test]
    fn abgleich_meldet_edit_play_und_entwurf_statt_gleichheit_zu_erfinden() {
        let mut ui =
            json!({"frisch":true,"projekt":"Set","revision":"r1","muster":"m1","entwurf":false});
        let live = json!({"aktiv":true,"projekt":"Set","revision":"r1","muster":"m2"});
        assert_eq!(
            abgleich(&ui, Some("Set"), Some("r1"), &live)["gruende"],
            json!(["anderesSpielmuster"])
        );
        ui["muster"] = json!("m2");
        assert_eq!(
            abgleich(&ui, Some("Set"), Some("r1"), &live)["status"],
            "gleich"
        );
        ui["entwurf"] = json!(true);
        assert_eq!(
            abgleich(&ui, Some("Set"), Some("r1"), &live)["status"],
            "abweichung"
        );
    }

    /// Der Kontext sagt, aus welchem Projekt der Klang der Engine stammt — `null`, solange sie keinen geladen hat.
    #[test]
    fn kontext_nennt_die_herkunft_des_klangs() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        let k = schnappschuss(&state, Seqadresse::Global, None, false).unwrap();
        assert_eq!(k.get("klangHerkunft"), Some(&Value::Null));
        state
            .geraete_folger
            .merke_herkunft(0, Some(("Anderes".into(), 4)));
        let k = schnappschuss(&state, Seqadresse::Global, None, false).unwrap();
        assert_eq!(
            k["klangHerkunft"],
            json!({"projekt":"Anderes","editRevision":4})
        );
        let deck = DeckId::von_kurz("b").unwrap();
        state.setze_deck_inhalt(deck, crate::server::protocol::Deckinhalt::Sequenzer);
        let k = schnappschuss(&state, Seqadresse::Deck(deck), None, false).unwrap();
        assert_eq!(
            k.get("klangHerkunft"),
            Some(&Value::Null),
            "jede Adresse hat ihre eigene"
        );
    }

    #[test]
    fn planquelle_gilt_nur_fuer_dieselbe_revision_und_audioepoche() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        let p = super::super::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Global,
            "Test",
            "id",
        )
        .unwrap();
        let r = Register::default();
        r.plan(255, 8, 3, Some("r1".into()), Arc::new(p));
        let bindung = json!({"aktiv":true,"streamEpoche":8,"zeitlinienEpoche":3,"revision":"r1"});
        assert!(r.quelle(255, &bindung).is_some());
        let mut neu = bindung.clone();
        neu["revision"] = json!("r2");
        assert!(r.quelle(255, &neu).is_none());
        neu = bindung.clone();
        neu["streamEpoche"] = json!(9);
        assert!(r.quelle(255, &neu).is_none());
        neu = bindung;
        neu["aktiv"] = json!(false);
        assert!(r.quelle(255, &neu).is_none());
    }

    #[test]
    fn klangrevision_ignoriert_musterwahl_und_erkennt_kanalklang() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        let mut p = super::super::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Global,
            "Test",
            "id",
        )
        .unwrap();
        let vorher = klang_revision(&p).unwrap();
        let seq = p.global_sequencer.as_mut().unwrap();
        seq.state.selected_pattern_id = seq.state.pattern_ids[1].clone();
        assert_eq!(klang_revision(&p).unwrap(), vorher);
        p.global_sequencer.as_mut().unwrap().state.gain_db = -30.0;
        assert_eq!(
            klang_revision(&p).unwrap(),
            vorher,
            "leiser gehört ist kein anderer Klang"
        );
        p.tracks[0].channel.gain_db = -12.0;
        assert_ne!(klang_revision(&p).unwrap(), vorher);
    }

    #[test]
    fn sitzungswache_entfernt_auch_vorzeitig_beendete_verbindungen() {
        let r = Register::default();
        {
            let _wache = r.sitzung(7);
            assert!(r.0.lock().unwrap().fenster.contains_key(&7));
        }
        assert!(!r.0.lock().unwrap().fenster.contains_key(&7));
    }

    /// Die schnelle Frage nennt Fenster und Zeitlinie, und sonst nichts.
    #[tokio::test]
    async fn nur_fenster_liest_weder_projekt_noch_klang() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        state.seq_kontext.anmelden(3);
        state.seq_kontext.melden(sicht(3, 1, "Set", true)).unwrap();
        let token = state.token.clone();
        let r = lesen(
            State(state),
            Query(Anfrage {
                token,
                projekt: None,
                seq_deck: None,
                mit_snapshot: false,
                nur_fenster: true,
            }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::OK);
        let rumpf = axum::body::to_bytes(r.into_body(), 1 << 20).await.unwrap();
        let v: Value = serde_json::from_slice(&rumpf).unwrap();
        assert_eq!(v["ui"][0]["projekt"], "Set");
        assert_eq!(v["ui"][0]["frisch"], true);
        assert!(v.pointer("/live/bindung").is_some());
        assert!(v.get("quelle").is_none() && v["live"].get("klangRevision").is_none());
    }

    #[tokio::test]
    async fn kontext_token_wird_vor_der_fachlichen_adresse_geprueft() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        let r = lesen(
            State(state),
            Query(Anfrage {
                token: "falsch".into(),
                projekt: None,
                seq_deck: Some("q".into()),
                mit_snapshot: false,
                nur_fenster: false,
            }),
        )
        .await;
        assert_eq!(r.status(), StatusCode::NOT_FOUND);
    }
}
