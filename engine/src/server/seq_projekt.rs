//! Ein vollständiger Sequenzerstand für den eigenen Produktionsarbeitsplatz.
//!
//! Der Status zeigt absichtlich nur den offenen Rasterplatz. Dieser reine
//! Leseweg nimmt dagegen alle acht Plätze unter derselben Spiegelfolge auf.
//! Anschließend übernimmt der bestehende Projektimport Instrumente, Samples,
//! Noten und Kanäle. Geschrieben wird ausschließlich über `/projekt` mit CAS.

use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::json;

use super::protocol::{AutomationBericht, Deckinhalt, EffektWahl, Mischung};
use super::state::{AppState, SeqKanalzug};
use crate::commands::Seqadresse;
use crate::deck::DeckId;
use crate::projekt::{NoteMode, Project, TrackContent, VoiceMode};

/// Ein Halt hebt die Projektbindung nicht auf. Ein anschließendes seqStart
/// startet deshalb wieder den kanonischen Plan statt des verdrängten Rasters.
pub(super) fn gebundenes_projekt(state: &AppState, deck: Option<DeckId>) -> Option<String> {
    let stand = state.seq_zeitlinien_abonnieren();
    let index = deck.map_or(0, |d| d.index() + 1);
    match &stand.borrow()[index] {
        Some(super::protocol::Event::SeqZeitlinie {
            projekt: Some(name),
            ..
        }) => Some(name.clone()),
        _ => None,
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct SnapshotAnfrage {
    #[serde(default)]
    token: String,
    seq_deck: Option<String>,
    name: Option<String>,
    vorlage: Option<String>,
}

fn adresse(deck: Option<&str>) -> Result<Seqadresse, String> {
    match deck {
        None => Ok(Seqadresse::Global),
        Some(s) => DeckId::von_kurz(s)
            .map(Seqadresse::Deck)
            .ok_or_else(|| "seqDeck muss ein Deck von a bis p benennen".into()),
    }
}

/// Keine Datei, keine Audiobefehle und keine Änderung des laufenden Transports.
pub(super) async fn snapshot(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<SnapshotAnfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let adresse = match adresse(anfrage.seq_deck.as_deref()) {
        Ok(a) => a,
        Err(text) => return (StatusCode::BAD_REQUEST, text).into_response(),
    };
    let name = anfrage.name.as_deref().unwrap_or("Sequenzer");
    if !super::projekte::name_erlaubt(name) {
        return (StatusCode::BAD_REQUEST, "Projektname ist nicht erlaubt").into_response();
    }
    if !matches!(anfrage.vorlage.as_deref(), None | Some("snapshot" | "leer")) {
        return (StatusCode::BAD_REQUEST, "vorlage ist leer oder snapshot").into_response();
    }
    // Die neue Identität gehört dem neuen Dokument, nie einer vorhandenen
    // Schnittdatei. Der anschließende PUT muss erwartet=neu benutzen.
    let mut zufall = [0u8; 16];
    if let Err(e) = crate::zufall::fuelle(&mut zufall) {
        return (
            StatusCode::INTERNAL_SERVER_ERROR,
            format!("Projektkennung konnte nicht erzeugt werden: {e}"),
        )
            .into_response();
    }
    let identitaet = zufall
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    let projekt = if anfrage.vorlage.as_deref() == Some("leer") {
        leeres_projekt(adresse, name, &identitaet).map(|p| (p, None))
    } else {
        projekt_und_herkunft_aus_spiegel(&state, adresse, name, &identitaet)
    };
    match projekt {
        Ok((projekt, herkunft)) => match rumpf_mit_herkunft(&projekt, herkunft) {
            Ok(rumpf) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(rumpf)).into_response(),
            Err(text) => (StatusCode::INTERNAL_SERVER_ERROR, text).into_response(),
        },
        Err(text) => (StatusCode::CONFLICT, text).into_response(),
    }
}

/// Der Rumpf der Antwort: das Projekt und oben `klangHerkunft` — aus welchem
/// Projekt (`projekt`, `editRevision`) der Klang an dieser Adresse stammt, `null`
/// vor dem ersten erfolgreichen Klangladen. Das Studio mergt den Spiegel nur in
/// dasselbe Projekt. Kein Teil des Dokuments: Die Migration legt das Feld beim
/// Schreiben nicht ab.
fn rumpf_mit_herkunft(
    projekt: &Project,
    herkunft: Option<(String, u64)>,
) -> Result<serde_json::Value, String> {
    let mut rumpf = serde_json::to_value(projekt).map_err(|e| e.to_string())?;
    rumpf
        .as_object_mut()
        .ok_or("Das Projekt ist kein Objekt")?
        .insert("klangHerkunft".into(), herkunft_feld(herkunft));
    Ok(rumpf)
}

/// Die Herkunft des Klangs, wie jede Antwort sie nennt: Projekt und `editRevision`, oder `null`.
pub(super) fn herkunft_feld(herkunft: Option<(String, u64)>) -> serde_json::Value {
    herkunft.map_or(
        serde_json::Value::Null,
        |(projekt, revision)| json!({"projekt": projekt, "editRevision": revision}),
    )
}

/// Der Kanalzug eines leeren Stücks: Sein Effektpaar ist ein Hall. „Raum“ am Gerät sendet dorthin, und mit dem Echo der
/// Vorgabe ratterte jeder Chorakkord im Achtel nach. Die Länge gehört dazu: Der Hall liest sie als Raumgröße von 0 bis 1,
/// die 2,0 der Vorgabe sind Echosekunden.
fn leerer_kanalzug() -> SeqKanalzug {
    SeqKanalzug::aus_mischung(&Mischung {
        seq_fx_typ: EffektWahl::Hall,
        seq_fx_laenge: 0.6,
        ..Mischung::default()
    })
}

/// Acht leere Plätze, vier Vorgabeinstrumente, 120 BPM und geschlossene Sends.
/// Dieser Weg liest keinen Live-Zustand und übernimmt keine Samplequellen.
///
/// Einzelschläge klingen nebeneinander, wie auf jeder neuen Spur des Studios: Einstimmig blendet der Instanzpool jede
/// Note über 8 ms ein, und eine Trommel verlöre ihren Anschlag.
fn leeres_projekt(adresse: Seqadresse, name: &str, identitaet: &str) -> Result<Project, String> {
    let seq = json!({"bpm":120.0,"stimmen":4,"platz":0,"klingt":0,"laeuft":false,
        "musterAlle":vec![vec![Vec::<bool>::new(); 4]; 8],"kettenLaenge":0});
    let dokument = match adresse {
        Seqadresse::Global => json!({"name":name,"sequenzer":seq}),
        Seqadresse::Deck(deck) => json!({"name":name,"decks":[{
            "deck":deck.kurz(),"inhalt":"sequenzer","sequenzer":seq
        }]}),
    };
    let mut projekt = crate::projekt::migration::decode(
        &dokument.to_string(),
        &format!("sequenzer-leer:{identitaet}"),
    )?;
    for spur in &mut projekt.tracks {
        if let TrackContent::Instrument { instrument } = &mut spur.content
            && instrument.note_mode == NoteMode::OneShot
        {
            instrument.voice_mode = VoiceMode::Poly;
            instrument.voice_limit = 32;
        }
    }
    projekt.extensions.insert(
        "seqArbeitsplatz".into(),
        json!({
            "adresse":match adresse { Seqadresse::Global=>"global", Seqadresse::Deck(d)=>d.kurz() },
            "kanalzug":leerer_kanalzug(),"spielweisenGespeichert":true
        }),
    );
    projekt.validate()?;
    Ok(projekt)
}

pub(super) fn projekt_aus_spiegel(
    state: &AppState,
    adresse: Seqadresse,
    name: &str,
    identitaet: &str,
) -> Result<Project, String> {
    projekt_und_herkunft_aus_spiegel(state, adresse, name, identitaet).map(|(p, _)| p)
}

/// Wie [`projekt_aus_spiegel`], dazu die Herkunft des Klangs — in derselben
/// Spiegelfolge gelesen, damit sie zum Abzug passt: Ein Klangladen setzt Spiegel
/// und Herkunft in einer Folge.
pub(super) fn projekt_und_herkunft_aus_spiegel(
    state: &AppState,
    adresse: Seqadresse,
    name: &str,
    identitaet: &str,
) -> Result<(Project, Option<(String, u64)>), String> {
    // Nur die billige Momentaufnahme hält die Folge. Migration und
    // Validierung geschehen danach; der Audio-Callback hält kein Schloss.
    let (seq, kanalzug, presets, tonhoehen, spielweisen, herkunft) = state.in_audio_spiegel_folge(|| {
        if let Seqadresse::Deck(deck) = adresse
            && state.deck_inhalt(deck) != Deckinhalt::Sequenzer
        {
            return Err(format!("Deck {} führt keinen Sequenzer", deck.kurz()));
        }
        let spiegel = state.seq(adresse);
        let (arten, werte, presets) = spiegel.seq_klangstand();
        let mischung = state.seq_mischung(adresse);
        let groove = spiegel.seq_groove();
        // So viele Spuren, wie der Sequenzer breit ist. Der Import macht aus jeder
        // Zeile eine Instrumentspur.
        let breite = spiegel.seq_breite();
        let muster_alle: Vec<Vec<[bool; crate::audio::SCHRITTE]>> = spiegel
            .seq_muster_alle()
            .iter()
            .map(|platz| platz[..breite].to_vec())
            .collect();
        let noten_alle: Vec<Vec<[u8; crate::audio::SCHRITTE]>> = spiegel
            .seq_noten_alle_plaetze()
            .iter()
            .map(|platz| platz[..breite].to_vec())
            .collect();
        let velocity_alle: Vec<Vec<[u8; crate::audio::SCHRITTE]>> = spiegel
            .seq_velocity_alle()
            .iter()
            .map(|platz| platz[..breite].to_vec())
            .collect();
        let ratchet_alle: Vec<Vec<[u8; crate::audio::SCHRITTE]>> = spiegel
            .seq_ratchets_alle()
            .iter()
            .map(|platz| platz[..breite].to_vec())
            .collect();
        let kanalzug = SeqKanalzug::aus_mischung(&mischung).mit_breite(breite);
        let seq = json!({
            "bpm": spiegel.seq_bpm(), "note": spiegel.seq_note(),
            "stimmen": spiegel.seq_stimmen(), "platz": spiegel.seq_platz(),
            "klingt": spiegel.seq_platz(), "laeuft": false,
            "gainDb": mischung.seq_gain_db,
            "musterAlle": muster_alle,
            "notenAlle": noten_alle,
            "gatesAlle": spiegel.seq_gates_alle(),
            "velocityAlle": velocity_alle,
            "ratchetAlle": ratchet_alle,
            "automationAlle": spiegel.seq_automation_alle().map(AutomationBericht::from),
            "klaenge": arten[..breite].iter().map(|art| art.name()).collect::<Vec<_>>(),
            "klangWerte": &werte[..breite],
            "clipPfade": super::state::spuren_bis(&spiegel.seq_clip_pfade(), breite),
            "clipAusschnitte": super::state::spuren_bis(&spiegel.seq_clip_ausschnitte(), breite),
            "choke": &spiegel.seq_choke()[..breite],
            "swing": groove.swing, "humanizeMs": groove.humanize_ms,
            "humanizeVelocity": groove.humanize_velocity,
            "kettenLaenge": spiegel.seq_ketten_laenge(), "kette": spiegel.seq_kette(),
            "stimmenGainDb": &mischung.seq_stimme_gain_db[..breite],
            "stimmenEq": &mischung.seq_stimme_eq[..breite],
            "stimmenIsolator": &mischung.seq_stimme_isolator[..breite],
            "stimmenFilter": &mischung.seq_stimme_filter[..breite],
            "stimmenGuete": &mischung.seq_stimme_guete[..breite],
            "stimmenFilterTyp": &mischung.seq_stimme_filter_typ[..breite],
            "stimmenSend": &mischung.seq_stimme_send[..breite],
        });
        Ok((
            seq,
            kanalzug,
            presets,
            mischung.seq_clip_tonhoehe,
            spiegel.seq_spielweisen(),
            state.geraete_folger.herkunft(adresse.index()),
        ))
    })?;
    let adresse_text = match adresse {
        Seqadresse::Global => "global".to_string(),
        Seqadresse::Deck(deck) => deck.kurz().to_string(),
    };
    let bpm = seq["bpm"].as_f64().ok_or("Sequenzertempo fehlt")?;
    let dokument = match adresse {
        Seqadresse::Global => json!({"name":name,"sequenzer":seq}),
        Seqadresse::Deck(deck) => json!({"name":name,"decks":[{
            "deck":deck.kurz(),"inhalt":"sequenzer","sequenzer":seq
        }]}),
    };
    let text = serde_json::to_string(&dokument).map_err(|e| e.to_string())?;
    let mut projekt =
        crate::projekt::migration::decode(&text, &format!("sequenzer-arbeitsplatz:{identitaet}"))?;
    projekt.tempo = crate::projekt::TempoMap::constant(bpm);
    // Presetkennungen sind Beschriftungen; der Klang ist bereits vollständig
    // in den kanonischen Instrumentenparametern gespeichert.
    for (index, (track, preset)) in projekt.tracks.iter_mut().zip(presets).enumerate() {
        track.channel.effects = state
            .effektfolgen
            .effekte(crate::audio::EffektZiel::Stimme {
                seq_deck: match adresse {
                    Seqadresse::Global => None,
                    Seqadresse::Deck(d) => Some(d),
                },
                stimme: index as u8,
            });
        if !track.channel.effects.is_empty() {
            track
                .channel
                .legacy_parameters
                .insert("lv2SerialEffects".into(), json!(true));
        }
        if let TrackContent::Instrument { instrument } = &mut track.content {
            let spiel = spielweisen[index];
            instrument.voice_mode = match spiel.modus {
                super::protocol::Spielweise::Poly => VoiceMode::Poly,
                super::protocol::Spielweise::Legato => VoiceMode::Legato,
                _ => VoiceMode::MonoRetrigger,
            };
            instrument.voice_limit = if instrument.voice_mode == VoiceMode::Poly {
                32
            } else {
                1
            };
            instrument.glide_ms = spiel.uebergang_ms;
            instrument
                .parameters
                .insert("sustain".into(), json!(spiel.sustain));
            instrument
                .parameters
                .insert("presetId".into(), json!(preset));
            instrument
                .parameters
                .insert("sampleTonhoehe".into(), json!(tonhoehen[index]));
        }
    }
    projekt.extensions.insert(
        "seqArbeitsplatz".into(),
        json!({"adresse":adresse_text,"kanalzug":kanalzug,"spielweisenGespeichert":true}),
    );
    projekt.validate()?;
    Ok((projekt, herkunft))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::{KlangParam, Klangart, Stimme};

    fn state() -> Arc<AppState> {
        AppState::mit_audio("127.0.0.1:7788", None, None, true).expect("Testzustand")
    }

    #[test]
    fn leere_vorlage_hat_keine_altlasten_und_ist_adressiert() {
        for adresse in [
            Seqadresse::Global,
            Seqadresse::Deck(DeckId::von_kurz("b").unwrap()),
        ] {
            let p = leeres_projekt(adresse, "Leer", "neu").unwrap();
            assert!(p.sources.is_empty());
            assert!(p.patterns.iter().all(|m| m.notes.is_empty()));
            assert_eq!(p.patterns.len(), 8);
            assert_eq!(p.tracks.len(), 4);
            assert!(p.tracks.iter().all(|t| t.channel.effect_send == 0.0));
            assert!(
                p.extensions["seqArbeitsplatz"]["kanalzug"]["seqStimmeSend"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .all(|send| send.as_f64() == Some(0.0))
            );
            assert!(p.tracks.iter().all(|t| matches!(&t.content,
                TrackContent::Instrument { instrument } if instrument.sample_source_id.is_none())));
            // Kick, Snare und Hat klingen mehrstimmig mit vollem Anschlag, der Bass löst sich ab.
            let spielweisen: Vec<_> = p
                .tracks
                .iter()
                .map(|t| match &t.content {
                    TrackContent::Instrument { instrument } => {
                        (instrument.voice_mode, instrument.voice_limit)
                    }
                    _ => unreachable!("die leere Vorlage hat nur Instrumente"),
                })
                .collect();
            let (schlag, bass) = ((VoiceMode::Poly, 32), (VoiceMode::MonoRetrigger, 1));
            assert_eq!(spielweisen, [schlag, schlag, schlag, bass]);
            let seq = match adresse {
                Seqadresse::Global => &p.global_sequencer.as_ref().unwrap().state,
                Seqadresse::Deck(d) => p.decks[d.index()].sequencer.as_ref().unwrap(),
            };
            assert_eq!(seq.tempo_bpm, 120.0);
            assert!(!seq.playing);
            assert_eq!(seq.selected_pattern_id, seq.pattern_ids[0]);
        }
    }

    /// „Raum“ ist im neuen Stück ein Raum.
    #[test]
    fn nur_ein_leeres_stueck_beginnt_mit_dem_hall() {
        let paar = |p: &Project| {
            super::super::state::projekt_kanalzug(&p.extensions)
                .unwrap()
                .effektpaar()
        };
        let echo = (EffektWahl::Echo, 0.5, 2.0, 0.5);
        for adresse in [
            Seqadresse::Global,
            Seqadresse::Deck(DeckId::von_kurz("b").unwrap()),
        ] {
            let mut p = leeres_projekt(adresse, "Leer", "neu").unwrap();
            assert_eq!(paar(&p), (EffektWahl::Hall, 0.5, 0.6, 0.5));
            p.extensions.insert(
                "seqArbeitsplatz".into(),
                json!({"kanalzug":SeqKanalzug::default()}),
            );
            assert_eq!(paar(&p), echo);
            p.extensions.remove("seqArbeitsplatz");
            assert_eq!(paar(&p), echo);
        }
        let abzug = projekt_aus_spiegel(&state(), Seqadresse::Global, "Abzug", "alt").unwrap();
        assert_eq!(paar(&abzug), echo);
    }

    #[test]
    fn snapshot_behaelt_alle_acht_plaetze_und_echte_klangparameter() {
        let s = state();
        let spiegel = s.seq(Seqadresse::Global);
        spiegel.setze_seq_klang(Stimme::Bass, Klangart::Acid);
        spiegel.setze_seq_klang_param(Stimme::Bass, KlangParam::Guete, 6.5);
        for platz in 0..crate::audio::SLOTS {
            spiegel.setze_seq_platz(platz);
            spiegel.setze_seq_schritt(Stimme::Bass, platz, true);
            spiegel.setze_seq_note(Stimme::Bass, platz, 24 + platz as u8);
            spiegel.setze_seq_velocity(Stimme::Bass, platz, 80 + platz as u8);
            spiegel.setze_seq_gate(platz, 2 + platz as u8);
        }
        s.spiegle_seq_mischung(Seqadresse::Global, |m| {
            m.seq_stimme_gain_db[3] = -11.0;
            m.seq_stimme_filter[3] = -0.4;
            m.seq_clip_tonhoehe[3] = -3.25;
        });
        let p = projekt_aus_spiegel(&s, Seqadresse::Global, "Produktion", "eindeutig")
            .expect("vollständiger Snapshot");
        let seq = p.global_sequencer.as_ref().expect("global");
        assert_eq!(seq.state.pattern_ids.len(), 8);
        assert_eq!(seq.state.selected_pattern_id, seq.state.pattern_ids[7]);
        for (platz, id) in seq.state.pattern_ids.iter().enumerate() {
            let pattern = p.patterns.iter().find(|x| &x.id == id).unwrap();
            assert_eq!(pattern.notes.len(), 1);
            let note = &pattern.notes[0];
            assert_eq!(note.pitch, 24 + platz as u8);
            assert_eq!(note.velocity, 80 + platz as u8);
            assert_eq!(note.start.tick, platz as i64 * 240);
            assert_eq!(note.duration.tick, (2 + platz as i64) * 240);
        }
        let track = p.tracks.iter().find(|t| t.id == seq.track_ids[3]).unwrap();
        let TrackContent::Instrument { instrument } = &track.content else {
            panic!("Instrument")
        };
        assert_eq!(instrument.name, "acid");
        assert_eq!(instrument.voice_mode, VoiceMode::Poly);
        assert_eq!(instrument.voice_limit, 32);
        assert_eq!(instrument.parameters["guete"], json!(6.5));
        assert_eq!(instrument.parameters["sampleTonhoehe"], json!(-3.25));
        assert_eq!(track.channel.gain_db, -11.0);
        assert!((track.channel.filter.position + 0.4).abs() < 1e-6);
        assert_eq!(spiegel.seq_platz(), 7, "Lesen schaltet keinen Platz um");
        assert!(spiegel.seq_muster_alle()[0][3][0]);
    }

    #[test]
    fn snapshot_eines_decks_uebernimmt_nur_dessen_instrumente() {
        let s = state();
        let deck = DeckId::von_kurz("b").unwrap();
        assert!(projekt_aus_spiegel(&s, Seqadresse::Deck(deck), "Neu", "id").is_err());
        s.setze_deck_inhalt(deck, Deckinhalt::Sequenzer);
        s.seq(Seqadresse::Global)
            .setze_seq_schritt(Stimme::Kick, 0, true);
        s.seq(Seqadresse::Deck(deck))
            .setze_seq_schritt(Stimme::Bass, 5, true);
        let p = projekt_aus_spiegel(&s, Seqadresse::Deck(deck), "Neu", "id").unwrap();
        assert!(p.global_sequencer.is_none());
        assert!(p.decks[0].sequencer.is_none());
        assert_eq!(p.decks[1].sequencer.as_ref().unwrap().pattern_ids.len(), 8);
        assert_eq!(p.patterns.iter().map(|p| p.notes.len()).sum::<usize>(), 1);
        assert!(
            p.tracks
                .iter()
                .all(|t| t.deck_id.as_ref() == Some(&p.decks[1].id))
        );
    }

    /// Ein Abzug hat sechzehn Spuren, bis jemand erweitert.
    ///
    /// Mit der Decke statt der Breite trüge jedes neue Projekt so viele Spuren, wie die
    /// Engine höchstens führt. Wer Spur 20 anlegt und belegt, bekommt zwanzig Spuren
    /// mit der Note auf der zwanzigsten; geht er auf zwölf zurück, bleiben es zwanzig,
    /// die letzten acht ausgeschaltet — dieselbe Regel, mit der unter sechzehn eine
    /// weggenommene Spur ihre Zeile behält.
    #[test]
    fn snapshot_hat_sechzehn_spuren_bis_zur_erweiterung() {
        let s = state();
        let spuren = |p: &Project| p.global_sequencer.as_ref().unwrap().track_ids.clone();
        let alt = projekt_aus_spiegel(&s, Seqadresse::Global, "Alt", "eins").unwrap();
        assert_eq!(spuren(&alt).len(), 16, "ohne Erweiterung sechzehn Spuren");

        let spiegel = s.seq(Seqadresse::Global);
        spiegel.setze_seq_stimmen(20);
        assert!(spiegel.setze_seq_schritt(Stimme::von_index(19), 0, true));
        let neu = projekt_aus_spiegel(&s, Seqadresse::Global, "Neu", "zwei").unwrap();
        let ids = spuren(&neu);
        assert_eq!(ids.len(), 20, "Spur 17 bis 20 sind dazugekommen");
        let zwanzig = neu.tracks.iter().find(|t| t.id == ids[19]).unwrap();
        assert!(zwanzig.enabled, "die zwanzigste laeuft");
        assert!(
            neu.patterns
                .iter()
                .flat_map(|m| m.notes.iter())
                .any(|n| n.track_id == ids[19] && n.start.tick == 0),
            "die Note auf Spur 20 ist mitgekommen"
        );

        spiegel.setze_seq_stimmen(12);
        let zurueck = projekt_aus_spiegel(&s, Seqadresse::Global, "Zurueck", "drei").unwrap();
        let ids = spuren(&zurueck);
        assert_eq!(ids.len(), 20, "die Breite bleibt");
        let an = |i: usize| {
            zurueck
                .tracks
                .iter()
                .find(|t| t.id == ids[i])
                .unwrap()
                .enabled
        };
        assert!(
            an(11) && !an(12) && !an(19),
            "zwoelf laufen, die uebrigen sind aus"
        );
    }

    #[test]
    fn snapshot_identitaet_ist_unabhaengig_vom_anzeigenamen() {
        let s = state();
        let a = projekt_aus_spiegel(&s, Seqadresse::Global, "Mein Muster", "eins").unwrap();
        let b = projekt_aus_spiegel(&s, Seqadresse::Global, "Mein Muster", "zwei").unwrap();
        assert_ne!(a.id, b.id);
        assert_eq!(a.name, b.name);
        assert_eq!(a.patterns.len(), 8);
        assert!(a.clips.is_empty());
    }

    #[test]
    fn frischer_spiegel_ist_gueltig_und_traegt_acht_musterrampen() {
        let s = state();
        let p = projekt_aus_spiegel(&s, Seqadresse::Global, "Beat", "frisch")
            .expect("Spiegel einer frischen Engine");
        let seq = p.global_sequencer.as_ref().expect("global");
        let ziele: Vec<_> = seq
            .state
            .pattern_ids
            .iter()
            .flat_map(|id| {
                &p.patterns
                    .iter()
                    .find(|m| &m.id == id)
                    .unwrap()
                    .automation_ids
            })
            .map(|id| {
                let lane = p.automation.iter().find(|l| &l.id == id).unwrap();
                (lane.target_id.clone(), lane.parameter.clone())
            })
            .collect();
        assert_eq!(ziele.len(), 8, "je Musterplatz eine Rampe");
        assert!(
            ziele.iter().all(|z| z == &ziele[0]),
            "alle auf demselben Ziel"
        );
    }

    #[test]
    fn snapshot_adresse_verwirft_ungueltige_decks() {
        assert!(adresse(Some("global")).is_err());
        assert!(adresse(Some("q")).is_err());
        assert!(adresse(Some("")).is_err());
        assert!(matches!(adresse(None), Ok(Seqadresse::Global)));
        assert!(matches!(adresse(Some("b")), Ok(Seqadresse::Deck(_))));
    }

    #[tokio::test]
    async fn snapshot_route_prueft_das_token_vor_der_adresse() {
        let response = snapshot(
            State(state()),
            Query(SnapshotAnfrage {
                token: "falsch".into(),
                seq_deck: Some("q".into()),
                name: None,
                vorlage: None,
            }),
        )
        .await;
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }
}
