//! Klangrestauration für genau die gebundene kanonische Sequenzerzeitlinie.
//!
//! Nur Steuerpfad: Dokument und alle Quellen werden vollständig vorbereitet,
//! bevor ein gemeinsamer Klangstapel den Callback erreicht. Das freie
//! Notenmodell bleibt im Plan; es wird nicht in das Legacy-Raster zurückgebaut.

use std::sync::Arc;
use std::sync::atomic::Ordering;

use crate::audio::geraete::{GeraeteEintrag, GeraeteSatz, GeraeteStimme};
use crate::audio::klangbank::{self, Bankbedarf};
use crate::audio::{
    KLANG_PARAM_ZAHL, KlangParam, Klangart, SampleAusschnitt, Stimme, StimmenModus,
};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use crate::projekt::geraete::bankbedarf::bankbedarf;
use crate::projekt::geraete::material::{self, Aufnahme};
use crate::projekt::{Project, SequencerState, Track, TrackContent, VoiceMode, mustertempo};
use crate::server::protocol::{Deckinhalt, ErrorCode, Event, Filterwahl, Mischung};
use crate::server::state::{AppState, SeqKanalzug};

use super::{UebersetzteZeitlinie, ZeitlinienAuftrag, fehler, slices};

type Fehler = (ErrorCode, String);

#[derive(Clone, Copy)]
pub(super) struct Absicht {
    generation: u64,
    clips: [u64; crate::audio::MAX_STIMMEN],
}

/// Registrierung beim Empfang, damit ein späteres Pad-/Musterladen gewinnt.
pub(super) fn reserviere(state: &AppState, adresse: Seqadresse) -> Absicht {
    state.in_audio_spiegel_folge(|| {
        let seq = state.seq(adresse);
        Absicht {
            generation: seq.neue_seq_muster_generation(),
            clips: std::array::from_fn(|i| seq.neue_seq_clip_generation(Stimme::von_index(i))),
        }
    })
}

fn schlecht(text: impl Into<String>) -> Fehler {
    (ErrorCode::BadRequest, text.into())
}

pub(super) fn besitzer(projekt: &Project, deck: Option<DeckId>) -> Result<&SequencerState, Fehler> {
    match deck {
        None => projekt.global_sequencer.as_ref().map(|s| &s.state),
        Some(deck) => projekt
            .decks
            .iter()
            .find(|d| d.address == deck.index() as u8)
            .and_then(|d| d.sequencer.as_ref()),
    }
    .ok_or_else(|| schlecht("Das Projekt enthält an dieser Adresse keinen Sequenzer"))
}

/// Audio-/Automationsspuren belegen keine Synthstimme. Deaktivierte
/// Instrumente behalten dagegen ihren Index, auch vor einer aktiven Spur.
pub(super) fn besitzerspuren(
    projekt: &Project,
    deck: Option<DeckId>,
) -> Result<Vec<&Track>, Fehler> {
    let ids = match deck {
        None => projekt.global_sequencer.as_ref().map(|s| &s.track_ids),
        Some(deck) => projekt
            .decks
            .iter()
            .find(|d| d.address == deck.index() as u8)
            .map(|d| &d.track_ids),
    }
    .ok_or_else(|| schlecht("Der Besitzer der Sequenzerzeitlinie fehlt"))?;
    ids.iter()
        .map(|id| {
            projekt
                .tracks
                .iter()
                .find(|t| &t.id == id)
                .ok_or_else(|| schlecht(format!("Sequenzer-Spur {} fehlt", id.0)))
        })
        .filter_map(|track| match track {
            Ok(t) if matches!(t.content, TrackContent::Instrument { .. }) => Some(Ok(t)),
            Ok(_) => None,
            Err(e) => Some(Err(e)),
        })
        .collect()
}

/// Nur die Laufzeitkopie ändert sich. Die gespeicherte Projektdatei und ihre
/// Revision bleiben beim Starten/Anhalten unverändert.
pub(super) fn setze_transport(
    projekt: &mut Project,
    deck: Option<DeckId>,
    spielen: Option<bool>,
) -> Result<(), Fehler> {
    let Some(spielen) = spielen else {
        return Ok(());
    };
    match deck {
        None => match projekt.global_sequencer.as_mut() {
            Some(seq) => seq.state.playing = spielen,
            None => return Err(schlecht("Das Projekt enthält keinen globalen Sequenzer")),
        },
        Some(deck) => {
            let d = projekt
                .decks
                .iter_mut()
                .find(|d| d.address == deck.index() as u8)
                .ok_or_else(|| schlecht(format!("Projekt kennt Deck {} nicht", deck.kurz())))?;
            if let Some(seq) = d.sequencer.as_mut() {
                seq.playing = spielen;
            } else {
                d.transport.playing = spielen;
            }
        }
    }
    Ok(())
}

struct Klang {
    stimme: Stimme,
    /// Der Name der Spur, für die Sätze.
    name: String,
    art: Klangart,
    werte: [f32; KLANG_PARAM_ZAHL],
    preset: Option<String>,
    modus: StimmenModus,
    spielstand: super::super::state::SeqSpielstand,
    choke: u8,
    quelle: Option<(String, Option<SampleAusschnitt>)>,
    /// Werte, Pegel und Saat einer Gerätestimme.
    geraet: Option<Geraeteklang>,
    /// An einer Spur, deren Gerät eine Aufnahme liest: die Aufnahme, falls eine geladen ist, und ob das Gerät ihre
    /// zerlegte Stimme braucht.
    material: Option<(Option<Aufnahme>, bool)>,
}

/// Eine geladene Gerätestimme: ihr Eintrag für den Satz, das Gerät, zu dem sie
/// gehört (`None`: Gerätestimme ohne Geräteeintrag, Saat aus dem Spurindex), und
/// die Spur. Der Folger (`geraete_folger.rs`) wendet nach einem Schreiben nur auf
/// eine Stimme an, die noch dieselbe Spur mit derselben Gerätestimme trägt.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::server) struct Geraeteklang {
    pub(in crate::server) eintrag: GeraeteEintrag,
    pub(in crate::server) geraet: Option<String>,
    pub(in crate::server) spur: crate::projekt::ObjectId,
}

/// Der Geräteeintrag einer Spur auf `stimme`: `Ok(None)`, wenn ihr Klang keine
/// Gerätestimme ist; eine Kennung ausserhalb der Tafel ist eine Absage mit Satz.
pub(in crate::server) fn geraeteklang(
    geraete: Option<&crate::projekt::geraete::Beatgeraete>,
    track: &Track,
    stimme: Stimme,
) -> Result<Option<Geraeteklang>, String> {
    // Derselbe Kern wie der Offline-Zwilling: Werte, Gerät und Saat einer Gerätespur
    // liest nur `spurklang`, damit Render und Live denselben Klang laden.
    let Some(k) = crate::projekt::geraete::spurklang(geraete, track)? else {
        return Ok(None);
    };
    Ok(Some(Geraeteklang {
        eintrag: GeraeteEintrag {
            stimme,
            art: k.art,
            werte: k.werte,
            // Live trägt der Stimmenkanal den Spurpegel; offline der kanonische Kanal (dort `None`).
            pegel_db: Some(track.channel.gain_db as f32),
            saat: k.saat,
        },
        geraet: k.geraet,
        spur: track.id.clone(),
    }))
}

struct Klangstand {
    effektfolgen: Vec<Vec<crate::projekt::Effect>>,
    rate: u32,
    stimmen: u8,
    klaenge: Vec<Klang>,
    /// Effektpaar, Send A, Pan und Mix des Projekts in der Stimmenfolge des Besitzers (`projekt::seqmix`).
    busse: crate::projekt::seqmix::Busse,
    kanalzug: SeqKanalzug,
    gain_db: f32,
    bpm: f64,
    swing: f32,
    humanize: (f32, f32),
    platz: usize,
    /// Sätze, die keine Absage sind, für die Antwort.
    hinweise: Vec<String>,
    /// Die Sätze über Spuren, deren Datei fehlt.
    stille: Vec<String>,
    /// Projekt (Name, `editRevision`), aus dem dieser Klang stammt; der Folger merkt es
    /// sich nach dem erfolgreichen Laden.
    herkunft: Option<(String, u64)>,
    /// Welche Klangbänke dieses Stück spielt.
    baenke: Bankbedarf,
}

struct Vorbereitung {
    plan: UebersetzteZeitlinie,
    klang: Klangstand,
}

/// Der Klangstand eines Projekts: zuerst der Klangvertrag, der je Spur korrigiert,
/// was der Live-Stimmenkanal nicht abnehmen kann, und dafür einen Hinweis setzt;
/// dann der strenge Kern. Eine einzelne Spur macht damit kein Projekt stumm.
fn klangstand(projekt: &Project, deck: Option<DeckId>, rate: u32) -> Result<Klangstand, Fehler> {
    projekt.validate().map_err(schlecht)?;
    let (bereinigt, befunde) = crate::projekt::klangvertrag::bereinige(projekt, deck);
    let mut klang = klangstand_streng(&bereinigt, deck, rate)?;
    klang.baenke = bankbedarf(
        &bereinigt,
        &besitzerspuren(&bereinigt, deck)?,
        deck.is_none(),
    );
    if !befunde.is_empty() {
        let mut hinweise: Vec<String> = befunde.iter().map(|h| h.text()).collect();
        hinweise.append(&mut klang.hinweise);
        klang.hinweise = hinweise;
    }
    Ok(klang)
}

/// Der strenge Kern: jede Abweichung vom Live-Vertrag ist eine Absage. Hinter dem
/// Klangvertrag bleibt er die Notbremse. Das Projekt ist geprüft.
fn klangstand_streng(
    projekt: &Project,
    deck: Option<DeckId>,
    rate: u32,
) -> Result<Klangstand, Fehler> {
    let seq = besitzer(projekt, deck)?;
    let tracks = besitzerspuren(projekt, deck)?;
    // Die Grenze ist die Decke der Engine.
    if tracks.is_empty() || tracks.len() > crate::audio::MAX_STIMMEN {
        return Err(schlecht(format!(
            "Der Live-Sequenzer braucht zwischen 1 und {} Instrumentspuren; dieses Projekt hat {}",
            crate::audio::MAX_STIMMEN,
            tracks.len()
        )));
    }
    let mut mischung = crate::server::state::projekt_kanalzug(&projekt.extensions)
        .map_err(schlecht)?
        .mischung();
    let stimmen = tracks.iter().rposition(|t| t.enabled).map_or(1, |i| i + 1) as u8;
    let mut klaenge = Vec::with_capacity(tracks.len());
    let mut hinweise = Vec::new();
    let geraete = crate::projekt::geraete::lesen(projekt).map_err(schlecht)?;
    // Der Klang je Muster entscheidet mit, ob eine Aufnahme ihre zerlegte Stimme braucht.
    let liest_aufnahme = |t: &&Track| matches!(&t.content, TrackContent::Instrument { instrument } if material::liest_material(instrument));
    let tafel = if deck.is_none() && tracks.iter().any(liest_aufnahme) {
        super::klang_tafel_live(projekt)?
    } else {
        None
    };
    for (i, track) in tracks.iter().copied().enumerate() {
        let TrackContent::Instrument { instrument } = &track.content else {
            continue;
        };
        let art = Klangart::von_name(&instrument.name).ok_or_else(|| {
            schlecht(format!(
                "Spur {}: unbekannter Klang {}",
                i + 1,
                instrument.name
            ))
        })?;
        // Der bestehende Live-Quellvertrag ist Grundnote 36 / Polymaximum 32.
        // Andere Werte brauchen einen eigenen Audiobefehl; nicht still anders spielen.
        if instrument.root_note != 36
            || (instrument.voice_mode == VoiceMode::Poly && instrument.voice_limit != 32)
            || (instrument.voice_mode != VoiceMode::Poly && instrument.voice_limit != 1)
        {
            return Err(schlecht(format!(
                "Spur {}: Live unterstützt Grundnote 36, Poly/32 oder Mono/1",
                i + 1
            )));
        }
        // Charon gleitet über `acid.slideTauSeconds`, Lethe über `lethe.glideSeconds`, nicht über `glideMs`;
        // Tantalos gleitet in fester Zeit, sobald sich Noten überlappen.
        let gleiten_ms = match art {
            Klangart::Geraet(
                g @ (GeraeteStimme::AcidLadder
                | GeraeteStimme::MonoOta
                | GeraeteStimme::TensionString),
            ) if instrument.glide_ms != 0.0 => {
                let statt = match g {
                    GeraeteStimme::AcidLadder => "das Gleiten stellt acid.slideTauSeconds",
                    GeraeteStimme::MonoOta => "das Gleiten stellt lethe.glideSeconds",
                    _ => "überlappende Noten gleiten in fester Zeit",
                };
                hinweise.push(format!(
                    "Spur {}: glideMs wird für {} nicht ausgewertet; {statt}.",
                    i + 1,
                    instrument.name
                ));
                0.0
            }
            _ => instrument.glide_ms,
        };
        let frames = (gleiten_ms * f64::from(rate) / 1000.0).round();
        if !frames.is_finite() || frames > f64::from(u32::MAX) {
            return Err(schlecht(format!("Spur {}: Glidezeit ist zu groß", i + 1)));
        }
        let frames = frames as u32;
        let modus = match instrument.voice_mode {
            VoiceMode::Poly if frames == 0 => StimmenModus::Poly,
            VoiceMode::Poly => {
                return Err(schlecht(format!(
                    "Spur {}: Glide braucht Mono oder Legato",
                    i + 1
                )));
            }
            VoiceMode::MonoRetrigger if frames == 0 => StimmenModus::Mono,
            VoiceMode::MonoRetrigger => StimmenModus::Glide {
                gleit_frames: frames,
            },
            VoiceMode::Legato => StimmenModus::Legato {
                uebergang_frames: frames,
            },
        };
        let mut werte = KlangParam::vorgaben();
        // Eine Gerätestimme nimmt genau die Kennungen ihrer Tafel; jede andere, auch ein
        // alter Reglername, ist eine Absage mit Satz.
        let geraet = geraeteklang(geraete.as_ref(), track, Stimme::von_index(i))
            .map_err(|e| schlecht(format!("Spur {}: {e}", i + 1)))?;
        // Fehlt die Klangbank, bleibt die Spur still und sagt warum; Hekate spielt mit den übrigen.
        if let Some(g) = geraet.as_ref() {
            let fehlt = crate::audio::geraete::fehlende_baenke(g.eintrag.art, &g.eintrag.werte);
            if !fehlt.is_empty() {
                hinweise.push(format!("Spur {}: {}", i + 1, fehlt.join(" ")));
            }
        }
        for (name, value) in instrument.parameters.iter().filter(|_| geraet.is_none()) {
            if let Some(p) = KlangParam::von_name(name) {
                let wert = value.as_f64().filter(|v| v.is_finite()).ok_or_else(|| {
                    schlecht(format!("Spur {}: {name} ist keine endliche Zahl", i + 1))
                })? as f32;
                if !wert.is_finite() {
                    return Err(schlecht(format!("Spur {}: {name} ist zu groß", i + 1)));
                }
                werte[p.index()] = p.kanonisch(wert);
            } else if !matches!(
                name.as_str(),
                "presetId" | "sampleAusschnitt" | "sampleTonhoehe" | "sustain"
            ) {
                return Err(schlecht(format!(
                    "Spur {}: unbekannter Klangparameter {name}",
                    i + 1
                )));
            }
        }
        let ausschnitt = instrument
            .parameters
            .get("sampleAusschnitt")
            .filter(|v| !v.is_null())
            .map(|v| {
                serde_json::from_value::<SampleAusschnitt>(v.clone()).map_err(|e| {
                    schlecht(format!("Spur {}: ungültiger Sampleausschnitt: {e}", i + 1))
                })
            })
            .transpose()?;
        let quelle = instrument
            .sample_source_id
            .as_ref()
            .map(|id| {
                let source = projekt
                    .sources
                    .iter()
                    .find(|s| &s.id == id)
                    .ok_or_else(|| schlecht(format!("Spur {}: Samplequelle fehlt", i + 1)))?;
                if source.location.is_empty() {
                    return Err(schlecht(format!("Spur {}: Samplepfad fehlt", i + 1)));
                }
                Ok((source.location.clone(), ausschnitt))
            })
            .transpose()?;
        if quelle.is_none() && ausschnitt.is_some() {
            return Err(schlecht(
                "Ein Sampleausschnitt braucht seine Originalquelle",
            ));
        }
        let material = material::liest_material(instrument).then(|| {
            (
                material::aufnahme_der_spur(&projekt.sources, track),
                material::braucht_stimme(
                    track,
                    tafel.as_ref().map(|t| (t, Stimme::von_index(i))),
                    &projekt.automation,
                ),
            )
        });
        let channel = &track.channel;
        // Das kanonische Instrument ist maßgeblich.
        let tonhoehe = instrument
            .parameters
            .get("sampleTonhoehe")
            .map_or(Ok(0.0), |v| {
                v.as_f64()
                    .filter(|n| n.is_finite() && (-24.0..=24.0).contains(n))
                    .ok_or_else(|| {
                        schlecht(format!(
                            "Spur {}: Sampletonhöhe muss zwischen -24 und 24 Halbtönen liegen",
                            i + 1
                        ))
                    })
            })?;
        mischung.seq_clip_tonhoehe[i] = tonhoehe as f32;
        // Stumm und Solo gelten live wie im Render: als Tor des Sequenzers, das mit den Bussen kommt.
        if channel.trim_db != 0.0 {
            return Err(schlecht(format!(
                "Spur {}: Trim wird im Live-Stimmenkanal nicht unterstützt",
                i + 1
            )));
        }
        mischung.seq_stimme_gain_db[i] = channel.gain_db as f32;
        mischung.seq_stimme_eq[i] = channel.eq.map(|v| v as f32);
        mischung.seq_stimme_isolator[i] = channel.isolator;
        mischung.seq_stimme_filter[i] = channel.filter.position as f32;
        mischung.seq_stimme_guete[i] = channel.filter.resonance as f32;
        mischung.seq_stimme_filter_typ[i] = match channel.filter.kind {
            crate::projekt::FilterKind::Sweep => Filterwahl::Sweep,
            crate::projekt::FilterKind::Lp => Filterwahl::Lp,
            crate::projekt::FilterKind::Hp => Filterwahl::Hp,
            crate::projekt::FilterKind::Bp => Filterwahl::Bp,
        };
        mischung.seq_stimme_send[i] = channel.effect_send as f32;
        klaenge.push(Klang {
            stimme: Stimme::von_index(i),
            name: track.name.clone(),
            art,
            werte,
            modus,
            spielstand: super::super::state::SeqSpielstand::aus_modus(
                modus,
                rate,
                match instrument.parameters.get("sustain") {
                    None => false,
                    Some(v) => v
                        .as_bool()
                        .ok_or_else(|| schlecht("sustain muss boolesch sein"))?,
                },
            ),
            choke: instrument.choke_group,
            preset: instrument
                .parameters
                .get("presetId")
                .and_then(|v| v.as_str())
                .map(str::to_owned),
            quelle,
            geraet,
            material,
        });
    }
    let kanalzug = SeqKanalzug::aus_mischung(&mischung);
    kanalzug.pruefe().map_err(schlecht)?;
    if !(super::MIN_GAIN_DB..=super::MAX_GAIN_DB).contains(&(seq.gain_db as f32)) {
        return Err(schlecht("Sequenzerpegel liegt außerhalb des Live-Bereichs"));
    }
    // Das Tempo dessen, was der Plan spielt: Damit entstehen Echozeiten, Taktdelay und Inserts gleich richtig.
    let bpm = mustertempo::folge(projekt, seq).map_err(schlecht)?;
    if !mustertempo::BEREICH.contains(&bpm) {
        return Err(schlecht("Live-Sequenzertempo liegt außerhalb 40…220 BPM"));
    }
    let platz = seq
        .pattern_ids
        .iter()
        .position(|id| id == &seq.selected_pattern_id)
        .ok_or_else(|| schlecht("Ausgewähltes Muster fehlt"))?;
    let effektfolgen: Vec<_> = tracks
        .iter()
        .map(|t| {
            let mut effekte = t.channel.effects.clone();
            for e in &mut effekte {
                if !e.kind.ist_vollsignal_insert() {
                    e.mix *= t.channel.effekt_send_faktor();
                }
                // Ein Takttor hört auf die Anschläge einer anderen Spur dieses Sequenzers.
                crate::projekt::effekt_parameter::loese_torquelle(e, |id| {
                    tracks.iter().position(|t| t.id.0 == id)
                });
            }
            effekte
        })
        .collect();
    for folge in &effektfolgen {
        let _ = super::super::effektfolgen::gespeicherte_livewerte(folge).map_err(schlecht)?;
    }
    // Effektpaar, Send A, Pan und der Mix des Projekts: derselbe Weg wie im Render.
    let ids: Vec<crate::projekt::ObjectId> = tracks.iter().map(|t| t.id.clone()).collect();
    let busse = crate::projekt::seqmix::busse(projekt, seq, &ids, &tracks).map_err(schlecht)?;
    Ok(Klangstand {
        effektfolgen,
        rate,
        stimmen,
        klaenge,
        busse,
        kanalzug,
        gain_db: seq.gain_db as f32,
        bpm,
        swing: seq.groove.swing as f32,
        humanize: (
            seq.groove.humanize_ms as f32,
            seq.groove.humanize_velocity as f32,
        ),
        platz: platz.min(crate::audio::SLOTS - 1),
        hinweise,
        stille: Vec::new(),
        herkunft: None,
        baenke: Bankbedarf::default(),
    })
}

fn pruefe_absicht(state: &AppState, adresse: Seqadresse, absicht: Absicht) -> Result<(), Fehler> {
    let seq = state.seq(adresse);
    if seq.seq_muster_generation() != absicht.generation
        || Stimme::alle_bis(crate::audio::MAX_STIMMEN)
            .any(|s| seq.seq_clip_generation(s) != absicht.clips[s.index()])
    {
        return Err((
            ErrorCode::Verworfen,
            "Die Klangwahl wurde durch eine neuere Muster- oder Padwahl ersetzt".into(),
        ));
    }
    if let Seqadresse::Deck(deck) = adresse
        && (deck.index() >= state.aktive_kanaele()
            || state.deck_inhalt(deck) != Deckinhalt::Sequenzer)
    {
        return Err(schlecht(format!(
            "Deck {} zuerst auf Sequenzer umschalten",
            deck.kurz()
        )));
    }
    Ok(())
}

fn pruefe_audio(
    state: &AppState,
    adresse: Seqadresse,
    auftrag: ZeitlinienAuftrag,
) -> Result<(), Fehler> {
    let griff = state.audio();
    let audio = griff
        .as_ref()
        .ok_or_else(|| (ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into()))?;
    audio
        .pruefe_ereignisauftrag(auftrag.audio)
        .map_err(super::zeitlinien_fehler)?;
    if audio.abtastrate != auftrag.rate {
        return Err((
            ErrorCode::Verworfen,
            "Ausgabegerät wurde während des Klangladens gewechselt".into(),
        ));
    }
    let laeuft = match adresse {
        Seqadresse::Global => audio.telemetrie().seq_laeuft.load(Ordering::Relaxed),
        Seqadresse::Deck(d) => audio.telemetrie().decks[d.index()]
            .sequenzer
            .laeuft
            .load(Ordering::Relaxed),
    };
    // Sicherung gegen den laufenden LEGACY-Takt. Eine kanonische Zeitlinie setzt dieses Kennzeichen nicht — über
    // ihr wird im Lauf geladen (Rückgängig und Wiederholen der Oberfläche, `aktivieren` des MCP-Adapters).
    if laeuft {
        return Err(schlecht("Sequenzer vor dem Klangladen anhalten"));
    }
    Ok(())
}

/// Der Hörpegel (`seq_gain_db`) bleibt stehen: Er gehört dem Hörer, nicht dem Stück.
fn spiegel_mischung(ziel: &mut Mischung, quelle: Mischung) {
    ziel.seq_stimme_gain_db = quelle.seq_stimme_gain_db;
    ziel.seq_stimme_eq = quelle.seq_stimme_eq;
    ziel.seq_stimme_isolator = quelle.seq_stimme_isolator;
    ziel.seq_stimme_filter = quelle.seq_stimme_filter;
    ziel.seq_stimme_guete = quelle.seq_stimme_guete;
    ziel.seq_stimme_filter_typ = quelle.seq_stimme_filter_typ;
    ziel.seq_stimme_send = quelle.seq_stimme_send;
    ziel.seq_clip_tonhoehe = quelle.seq_clip_tonhoehe;
    ziel.seq_fx_typ = quelle.seq_fx_typ;
    ziel.seq_fx_beats = quelle.seq_fx_beats;
    ziel.seq_fx_laenge = quelle.seq_fx_laenge;
    ziel.seq_fx_daempfung = quelle.seq_fx_daempfung;
}

fn voll() -> Fehler {
    (
        ErrorCode::Ueberlastet,
        "Befehlspuffer voll; Klang und Pads bleiben unverändert".to_string(),
    )
}

/// Der Klangstapel einer Adresse, in der Reihenfolge, in der ihn der Callback verarbeitet. Nur gebaut, nichts
/// gesendet: Die Übergabe kennt damit seine Grösse, bevor der Planungsdienst die Zeitlinie installiert.
fn klangbefehle(
    adresse: Seqadresse,
    klang: &Klangstand,
    clips: &[Option<slices::VorbereiteterSlice>],
) -> Vec<AudioBefehl> {
    // So viel Speicher, wie das Projekt Spuren hat — mindestens die Startgrösse,
    // höchstens die Decke. Ein kleinerer Kasten als der vorhandene fährt im Callback
    // unbenutzt zurück; die Befehle unten für Spuren jenseits des Speichers laufen in
    // dessen Wachen und tun nichts.
    let spuren = klang
        .klaenge
        .len()
        .clamp(crate::audio::STARTSPUREN, crate::audio::MAX_STIMMEN);
    let mut befehle = vec![
        SeqBefehl::Spurspeicher(
            Box::new(crate::audio::Spurspeicher::roh(spuren)),
            klang.stimmen,
        )
        .an(adresse),
        SeqBefehl::Bpm(klang.bpm).an(adresse),
        SeqBefehl::Swing(klang.swing).an(adresse),
        SeqBefehl::Humanize(klang.humanize.0, klang.humanize.1).an(adresse),
    ];
    befehle.extend(
        klang
            .kanalzug
            .befehle(adresse, klang.bpm, crate::audio::MAX_STIMMEN as u8),
    );
    for k in &klang.klaenge {
        let mut sichtbar = [0.0; 3];
        for (i, p) in k.art.regler().iter().enumerate() {
            sichtbar[i] = k.werte[p.index()];
        }
        befehle.push(SeqBefehl::KlangSatz(k.stimme, k.art, sichtbar).an(adresse));
        for p in KlangParam::ALLE {
            befehle.push(SeqBefehl::KlangParam(k.stimme, p, k.werte[p.index()]).an(adresse));
        }
        befehle.push(SeqBefehl::Spielweise(k.stimme, k.modus).an(adresse));
        befehle.push(SeqBefehl::Sustain(k.stimme, k.spielstand.sustain).an(adresse));
        befehle.push(SeqBefehl::Choke(k.stimme, k.choke).an(adresse));
    }
    befehle.extend(
        geraetesaetze(klang)
            .into_iter()
            .map(|satz| SeqBefehl::GeraetSatz(Box::new(satz)).an(adresse)),
    );
    // Hinter den Klängen: Sends und Pan brauchen die Stimme an ihrem Platz.
    befehle.extend(klang.busse.befehle(adresse, klang.bpm));
    for (i, clip) in clips.iter().enumerate() {
        let stimme = Stimme::von_index(i);
        befehle.push(clip.as_ref().map_or_else(
            || SeqBefehl::Clip(stimme, None).an(adresse),
            |c| c.befehl(adresse, stimme),
        ));
    }
    befehle
}

/// Die Gerätesätze eines Klangstands: je Gerät ein Satz (ein Kit wechselt in einem
/// Block), in der Reihenfolge der Spuren; Gerätestimmen ohne Gerät zuletzt. Sie gehen
/// hinter den Klangsätzen in den Ring: Ein Satz schaltet keinen Klang um, er
/// braucht die Gerätestimme schon an ihrer Stelle.
fn geraetesaetze(klang: &Klangstand) -> Vec<GeraeteSatz> {
    saetze_aus(
        klang
            .klaenge
            .iter()
            .filter_map(|k| k.geraet.as_ref())
            .map(|k| (k.geraet.as_deref(), k.eintrag)),
    )
}

/// Einträge zu Sätzen: je Gerät einer (höchstens [`crate::audio::geraete::SATZ_MAX`]
/// Einträge), Einträge ohne Gerät zuletzt.
pub(in crate::server) fn saetze_aus<'a>(
    eintraege: impl Iterator<Item = (Option<&'a str>, GeraeteEintrag)>,
) -> Vec<GeraeteSatz> {
    let mut gruppen: Vec<(Option<&str>, Vec<GeraeteEintrag>)> = Vec::new();
    for (id, eintrag) in eintraege {
        match gruppen.iter_mut().find(|(g, _)| *g == id && id.is_some()) {
            Some((_, liste)) => liste.push(eintrag),
            None => gruppen.push((id, vec![eintrag])),
        }
    }
    gruppen.sort_by_key(|(id, _)| id.is_none());
    let mut saetze = Vec::new();
    for (_, liste) in gruppen {
        for stueck in liste.chunks(crate::audio::geraete::SATZ_MAX) {
            let mut satz = GeraeteSatz::neu();
            for e in stueck {
                satz.anhaengen(*e);
            }
            saetze.push(satz);
        }
    }
    saetze
}

fn pruefe_clip_rate(
    befehle: &[AudioBefehl],
    audio: &crate::audio::AudioHandle,
) -> Result<(), Fehler> {
    if befehle.iter().any(|b| {
        matches!(b, AudioBefehl::Seq(_, SeqBefehl::Clip(_, Some(c))) if !c.sampler_passt_fuer_rate(audio.abtastrate))
    }) {
        return Err((
            ErrorCode::Verworfen,
            "Samplevorbereitung gehört zu einem anderen Ausgabegerät".into(),
        ));
    }
    Ok(())
}

/// Der Stapel in den Ring. `freigabe` ist die vorbereitete, noch gesperrte Zeitlinie (Ereignisadresse und Epoche):
/// Dann gehen Stapel und Planfreigabe als ein Zug, vollständig oder gar nicht. Ohne sie (`None`) ist es der
/// blosse Stapel.
fn sende_stapel(
    audio: &crate::audio::AudioHandle,
    befehle: Vec<AudioBefehl>,
    freigabe: Option<(u8, u32)>,
    auftrag: ZeitlinienAuftrag,
) -> Result<(), Fehler> {
    match freigabe {
        Some((ziel, epoche)) => audio
            .sende_alle_und_gib_plan_frei(befehle, ziel, epoche, auftrag.audio)
            .map_err(|e| match e {
                crate::audio::EreignisFehler::TransportUeberlastet => voll(),
                anderer => super::zeitlinien_fehler(anderer),
            }),
        None if audio.sende_alle(befehle) => Ok(()),
        None => Err(voll()),
    }
}

/// Der Spiegel — erst, nachdem der Stapel im Ring steht.
fn spiegle_klang(
    state: &AppState,
    adresse: Seqadresse,
    klang: Klangstand,
    clips: Vec<Option<slices::VorbereiteterSlice>>,
) {
    let seq = state.seq(adresse);
    seq.setze_seq_stimmen(klang.stimmen);
    // Die Spurbreite deckt jede Spur des Projekts, auch ausgeschaltete am Ende: Ein
    // Abzug für die Klangübernahme muss mindestens so viele Spuren tragen wie das
    // geöffnete Projekt, sonst wiese `mergeSeqKlangSnapshot` ihn ab.
    //
    // Gesetzt, nicht erweitert: Das Aktivieren schreibt den ganzen Klangstand des
    // Projekts neu, wie das Laden einer Musterdatei.
    seq.setze_seq_breite(klang.klaenge.len());
    seq.setze_seq_bpm(klang.bpm);
    seq.setze_seq_swing(klang.swing);
    seq.setze_seq_humanize(klang.humanize.0, klang.humanize.1);
    seq.setze_seq_platz(klang.platz);
    // Ebenso, was wach bleibt: Die Bänke des vorigen Stücks gehen nach einer Minute aus dem Arbeitssatz.
    klangbank::setze_bedarf(adresse.index(), &klang.baenke);
    // Woher der Klang jetzt stammt: erst hier, nach dem Stapel im Ring — ein
    // gescheitertes Laden lässt die Herkunft des vorigen Klangs stehen.
    state
        .geraete_folger
        .merke_herkunft(adresse.index(), klang.herkunft.clone());
    state
        .geraete_folger
        .merke_stille(adresse.index(), klang.stille);
    // Was an Gerätestimmen jetzt klingt: der Vergleichsstand des Folgers.
    state.geraete_folger.merke_geladen(
        adresse.index(),
        klang
            .klaenge
            .iter()
            .filter_map(|k| k.geraet.clone())
            .collect(),
    );
    // Welche Aufnahme jedes Gerät jetzt liest.
    state.geraete_folger.merke_material(
        adresse.index(),
        klang
            .klaenge
            .iter()
            .filter_map(|k| {
                let (aufnahme, _) = k.material.as_ref()?;
                let geladen = clips.get(k.stimme.index()).is_some_and(|c| c.is_some());
                Some(super::geraete_folger::Geraetematerial {
                    stimme: k.stimme,
                    spur: k.geraet.as_ref()?.spur.clone(),
                    aufnahme: aufnahme.clone().filter(|_| geladen),
                    bestellung: 0,
                })
            })
            .collect(),
    );
    // Die Busse des Projekts: Ein Gerätewechsel baut den Sequenzer neu und stellt sie damit wieder her.
    state
        .geraete_folger
        .merke_busse(adresse.index(), Some(klang.busse.clone()));
    for k in klang.klaenge {
        seq.setze_seq_spielstand(k.stimme, k.spielstand);
        seq.setze_seq_klangstand(k.stimme, k.art, k.werte);
        seq.setze_seq_preset_kennung(k.stimme, k.preset.as_deref());
        seq.setze_seq_choke(k.stimme, k.choke);
    }
    state.spiegle_seq_mischung(adresse, |m| spiegel_mischung(m, klang.kanalzug.mischung()));
    for (i, clip) in clips.into_iter().enumerate() {
        let stimme = Stimme::von_index(i);
        match clip {
            Some(c) => c.in_spiegel(state, adresse, stimme),
            None => seq.setze_seq_clip(stimme, None),
        }
    }
}

/// Klangstapel in den Ring, danach — und nur danach — in den Spiegel: dieselben Bausteine wie die Übergabe des
/// Betriebs ([`uebernehme_und_schalte`]), aber als eigene Folge mit eigener Prüfung von Absicht und Gerät.
#[cfg(test)]
fn uebernehme(
    state: &AppState,
    adresse: Seqadresse,
    klang: Klangstand,
    clips: Vec<Option<slices::VorbereiteterSlice>>,
    absicht: Absicht,
    auftrag: ZeitlinienAuftrag,
    freigabe: Option<(u8, u32)>,
) -> Result<(), Fehler> {
    state.in_audio_spiegel_folge(|| {
        pruefe_absicht(state, adresse, absicht)?;
        pruefe_audio(state, adresse, auftrag)?;
        let mut befehle = klangbefehle(adresse, &klang, &clips);
        let folgen = (0..crate::audio::MAX_STIMMEN)
            .map(|i| super::super::effektfolgen::Folge {
                ziel: crate::audio::EffektZiel::Stimme {
                    seq_deck: match adresse {
                        Seqadresse::Global => None,
                        Seqadresse::Deck(d) => Some(d),
                    },
                    stimme: i as u8,
                },
                effekte: klang.effektfolgen.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        let (fx, fx_stand) = state
            .effektfolgen
            .vorbereite(folgen, klang.rate, klang.bpm)
            .map_err(schlecht)?;
        befehle.extend(fx);
        let griff = state.audio();
        let audio = griff
            .as_ref()
            .ok_or_else(|| (ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into()))?;
        pruefe_clip_rate(&befehle, audio)?;
        sende_stapel(audio, befehle, freigabe, auftrag)?;
        state.effektfolgen.merke(fx_stand);
        spiegle_klang(state, adresse, klang, clips);
        Ok(())
    })
}

/// Die erste Hälfte zurücknehmen. Hier fällt sie beim Dienst wieder, und der Stand der Adresse sagt allen
/// Sitzungen „aus“.
fn nimm_installation_zurueck(
    state: &AppState,
    audio: &crate::audio::AudioHandle,
    ziel: u8,
    epoche: u32,
    auftrag: ZeitlinienAuftrag,
    stream_epoche: u64,
) {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("absage_laesst_epoche_stehen") {
        return;
    }
    let ueberholt = matches!(
        audio.verwirf_vorbereitete_ereignisplanung(ziel, auftrag.audio),
        Err(crate::audio::EreignisFehler::Ueberholt)
    );
    // Auch wenn der Dienst nicht antwortet: Freigegeben wird diese Epoche nie, es klingt dort nichts.
    if !ueberholt {
        state.seq_zeitlinie_nach_absage(
            ziel,
            stream_epoche,
            epoche,
            audio.ereignisstand().map(Into::into),
        );
    }
}

#[cfg(test)]
type Haken = Box<dyn Fn(&AppState, &crate::audio::AudioHandle)>;

#[cfg(test)]
thread_local! {
    /// Test-Haken zwischen den zwei Hälften der Übergabe — nach der Installation beim Planungsdienst, vor dem
    /// Zug in den Ring. Nur so lässt sich im Test genau dorthin legen, was im Betrieb ein Rennen ist: eine Padwahl
    /// einer anderen Sitzung, ein Ring, den ein anderer Sender gerade füllt.
    static ZWISCHEN_DEN_HAELFTEN: std::cell::RefCell<Option<Haken>> = const { std::cell::RefCell::new(None) };
}

/// Die Übergabe an den Callback: Plan und Klang gemeinsam oder keiner von beiden.
///
/// Zuerst kommt alles, was absagen kann, ohne den Klang anzufassen; dann gehen
/// Klangstapel und Planfreigabe als ein Zug in den Ring, danach folgt der Spiegel.
fn uebernehme_und_schalte(
    state: &AppState,
    deck: Option<DeckId>,
    vorbereitet: Vorbereitung,
    clips: Vec<Option<slices::VorbereiteterSlice>>,
    absicht: Absicht,
    auftrag: ZeitlinienAuftrag,
    soll_abbrechen: &dyn Fn() -> bool,
) -> Result<super::Zeitlinienantwort, Fehler> {
    let adresse = super::adresse(deck);
    let ziel = super::ereignisadresse(deck);
    let Vorbereitung { plan, klang } = vorbereitet;
    if soll_abbrechen() {
        return Err((ErrorCode::Verworfen, "Klangladen wurde abgebrochen".into()));
    }
    let kein_dienst = || {
        (
            ErrorCode::KeinAudio,
            "Der Planungsdienst läuft nicht; Klang bleibt unverändert".to_string(),
        )
    };
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("klang_vor_plan") {
        if state
            .audio()
            .as_ref()
            .and_then(|a| a.ereignisstand())
            .is_none()
        {
            return Err(kein_dienst());
        }
        uebernehme(state, adresse, klang, clips, absicht, auftrag, None)?;
        return super::schalte_uebersetzte_zeitlinie(
            state,
            ziel,
            plan,
            soll_abbrechen,
            auftrag,
            None,
        );
    }
    let routing = super::routing_fuer_zeitlinie(&plan)?;
    let spuren = plan.routen.len() as u32;
    let (ereignisse, quelle, spielend) = (plan.ereignisse, plan.quelle, plan.spielend);
    let (revision, muster) = (plan.revision, plan.muster);
    let projektquelle = plan.projektquelle;
    let planer = plan.planer;
    let klang_tafel = plan.klang_tafel;
    state.in_audio_spiegel_folge(|| {
        pruefe_absicht(state, adresse, absicht)?;
        pruefe_audio(state, adresse, auftrag)?;
        let mut befehle = klangbefehle(adresse, &klang, &clips);
        // Klang je Muster: die Tafel hinter den Gerätesätzen (ein Platz schreibt nur in eine Zeile, die schon für
        // ihre Gerätestimme steht), vor der Planfreigabe. Ohne `extensions.musterKlang` kein Befehl.
        if let Some(tafel) = klang_tafel {
            befehle.push(SeqBefehl::KlangTafel(Some(tafel)).an(adresse));
        }
        // Kennt das Programm noch keinen Hörpegel, nimmt es einmal den Regler dieses Stücks.
        let regler = state.hoerpegel.vom_stueck(adresse, klang.gain_db);
        befehle.extend(regler.map(|db| SeqBefehl::GainDb(db).an(adresse)));
        let folgen = (0..crate::audio::MAX_STIMMEN)
            .map(|i| super::super::effektfolgen::Folge {
                ziel: crate::audio::EffektZiel::Stimme {
                    seq_deck: match adresse {
                        Seqadresse::Global => None,
                        Seqadresse::Deck(d) => Some(d),
                    },
                    stimme: i as u8,
                },
                effekte: klang.effektfolgen.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        let (fx, fx_stand) = state
            .effektfolgen
            .vorbereite(folgen, klang.rate, klang.bpm)
            .map_err(schlecht)?;
        befehle.extend(fx);
        // Ein Griff über beide Hälften: Solange er gehalten wird, tauscht kein Gerätewechsel den Stream.
        let griff = state.audio();
        let audio = griff.as_ref().ok_or_else(|| {
            (
                ErrorCode::KeinAudio,
                "Audio-Ausgabe läuft nicht".to_string(),
            )
        })?;
        audio
            .pruefe_ereignisauftrag(auftrag.audio)
            .map_err(super::zeitlinien_fehler)?;
        pruefe_clip_rate(&befehle, audio)?;
        // Der Stand für die Antwort wird vor der Übergabe gelesen: Fehlt der Dienst, ist das hier eine Absage und
        // nicht erst hinter dem ersetzten Klang.
        let stand_vorher = audio.ereignisstand().ok_or_else(kein_dienst)?;
        let stream_epoche = stand_vorher.stream_epoche;
        #[cfg(test)]
        let platzblick = !crate::ressourcen::mutanten::aktiv("ohne_platzblick");
        #[cfg(not(test))]
        let platzblick = true;
        if platzblick && !audio.hat_platz_fuer_stapel_mit_planfreigabe(befehle.len()) {
            return Err(voll());
        }
        let epoche = audio
            .bereite_ereignisplanung_vor(ziel, planer, routing, auftrag.audio)
            .map_err(|e| {
                let (code, text) = super::zeitlinien_fehler(e);
                (code, format!("{text}; Klang und Pads bleiben unverändert"))
            })?;
        #[cfg(test)]
        ZWISCHEN_DEN_HAELFTEN.with(|haken| {
            if let Some(zwischenruf) = haken.borrow().as_ref() {
                zwischenruf(state, audio);
            }
        });
        // Eine Padwahl im Handschlag sagt dann hier ab.
        #[cfg(test)]
        let spaete_absage = if crate::ressourcen::mutanten::aktiv("absicht_nach_installation") {
            pruefe_absicht(state, adresse, absicht).err()
        } else {
            None
        };
        #[cfg(not(test))]
        let spaete_absage: Option<Fehler> = None;
        let uebergabe = match spaete_absage {
            Some(absage) => Err(absage),
            None => sende_stapel(audio, befehle, Some((ziel, epoche)), auftrag),
        };
        if let Err((code, text)) = uebergabe {
            nimm_installation_zurueck(state, audio, ziel, epoche, auftrag, stream_epoche);
            return Err((
                code,
                format!("{text}; an dieser Adresse spielt keine Zeitlinie mehr"),
            ));
        }
        state.effektfolgen.merke(fx_stand);
        spiegle_klang(state, adresse, klang, clips);
        if let Some(db) = regler {
            state.spiegle(|m| m.seq_gain_db = db);
            state.hoerpegel.regler_steht();
        }
        // Die Übergabe ist geschehen, die Antwort ein Erfolg. Ein frischer Stand desselben Streams ist genauer.
        let stand = audio
            .ereignisstand()
            .filter(|s| s.stream_epoche == stream_epoche)
            .unwrap_or(stand_vorher);
        state
            .seq_kontext
            .plan(ziel, stream_epoche, epoche, revision.clone(), projektquelle);
        Ok(super::Zeitlinienantwort {
            quelle,
            spuren,
            ereignisse,
            stand: stand.into(),
            spielend,
            revision,
            muster,
            stream_epoche,
            zeitlinien_epoche: epoche,
            wartestelle: None,
        })
    })
}

/// Ob ein gescheiterter Clip nur seine Spur betrifft: Die Datei fehlt, ist nicht zu lesen oder trägt ihr Fenster nicht.
fn nur_diese_spur(state: &AppState, adresse: Seqadresse, e: &slices::VorbereitungsFehler) -> bool {
    e.liegt_an_der_datei() && slices::pruefe_ziel(state, adresse).is_ok()
}

/// Welche Spur schweigt und welche Datei ihr fehlt. Das Studio erkennt den Satz (`seqStilleSpuren` in
/// `ui/js/seq-projekt.js`) und zeigt ihn, gleich welche Spur gewählt ist.
fn stiller_satz(i: usize, klang: Option<&Klang>, pfad: &str, grund: &str) -> String {
    format!(
        "Spur {}: „{}“ bleibt still. {}",
        i + 1,
        klang.map_or("", |k| k.name.as_str()),
        super::super::mustervorhoeren::dateigrund(std::path::Path::new(pfad), grund)
    )
}

/// Die Clips aller Stimmen, in ihrer Reihenfolge. Eine Datei, die fehlt, lässt nur ihre Spur schweigen, und ein
/// Hinweis nennt Spur und Datei; jeder andere Fehler betrifft das ganze Laden.
///
/// Läuft ausserhalb des Brokerjobs, der das Projekt liest: Die Samplerarbeit benutzt dieselbe begrenzte Jobklasse und
/// würde sich selbst blockieren.
async fn clips_vorbereiten(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    klangstand: &Klangstand,
    absicht: Absicht,
    hinweise: &mut Vec<String>,
) -> Result<Vec<Option<slices::VorbereiteterSlice>>, Box<Event>> {
    let mut clips = Vec::with_capacity(crate::audio::MAX_STIMMEN);
    for i in 0..crate::audio::MAX_STIMMEN {
        if let Err((c, m)) = pruefe_absicht(state, adresse, absicht) {
            return Err(Box::new(fehler(id, c, m)));
        }
        let stimme = Stimme::von_index(i);
        let klang = klangstand.klaenge.get(i);
        // Ein Gerät, das seine Aufnahme liest. Fehlt die Datei, schweigt nur dieses Gerät, und die Antwort sagt es;
        // jeder andere Fehler betrifft das ganze Laden.
        if let Some((aufnahme, braucht_stimme)) = klang.and_then(|k| k.material.clone()) {
            let Some(aufnahme) = aufnahme else {
                clips.push(None);
                continue;
            };
            let vorbereitet = slices::bereite_aufnahme_vor(
                state,
                id,
                adresse,
                stimme,
                &aufnahme,
                braucht_stimme,
                absicht.clips[i],
            )
            .await;
            match vorbereitet {
                Ok(c) => clips.push(Some(c)),
                Err(e) if nur_diese_spur(state, adresse, &e) => {
                    hinweise.push(stiller_satz(i, klang, &aufnahme.ort, e.satz()));
                    clips.push(None);
                }
                Err(e) => return Err(Box::new(e.ereignis())),
            }
            continue;
        }
        let quelle = klang.and_then(|k| k.quelle.as_ref());
        let clip = match quelle {
            None => None,
            Some((pfad, ausschnitt)) => {
                let result = match ausschnitt {
                    Some(a) => {
                        slices::bereite_vor(
                            state,
                            id,
                            adresse,
                            stimme,
                            pfad.clone(),
                            *a,
                            absicht.clips[i],
                        )
                        .await
                    }
                    None => {
                        super::bereite_original_clip_vor(
                            state,
                            id,
                            adresse,
                            stimme,
                            pfad.clone(),
                            absicht.clips[i],
                        )
                        .await
                    }
                };
                match result {
                    Ok(c) => Some(c),
                    Err(e) if nur_diese_spur(state, adresse, &e) => {
                        hinweise.push(stiller_satz(i, klang, pfad, e.satz()));
                        match slices::stiller_ersatz(state, id, pfad, *ausschnitt).await {
                            Ok(c) => Some(c),
                            Err(e) => return Err(Box::new(e.ereignis())),
                        }
                    }
                    Err(e) => return Err(Box::new(e.ereignis())),
                }
            }
        };
        clips.push(clip);
    }
    Ok(clips)
}

pub(super) async fn aktivieren(
    state: &Arc<AppState>,
    id: u32,
    name: String,
    deck: Option<DeckId>,
    ab_takt: Option<f64>,
    auftrag: Result<ZeitlinienAuftrag, Fehler>,
    absicht: Absicht,
) -> Event {
    let auftrag = match auftrag {
        Ok(a) => a,
        Err((c, m)) => return fehler(id, c, m),
    };
    let adresse = super::adresse(deck);
    if let Err((c, m)) = pruefe_absicht(state, adresse, absicht) {
        return fehler(id, c, m);
    }
    // seqStop.ok bestätigt die Ringannahme. Die bereits bestätigte UI/MCP- Stopfolge
    // kann deshalb noch einen Callback lang alte Telemetrie sehen.
    for versuch in 0..=20 {
        match pruefe_audio(state, adresse, auftrag) {
            Ok(()) => break,
            Err((ErrorCode::BadRequest, _)) if versuch < 20 => {
                tokio::time::sleep(std::time::Duration::from_millis(5)).await;
            }
            Err((c, m)) => return fehler(id, c, m),
        }
    }
    let zustand = Arc::clone(state);
    let projektname = name.clone();
    let laden = state
        .ressourcen()
        .ausfuehren(
            crate::ressourcen::Bedarf {
                klasse: super::ZEITLINIE_KLASSE,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: super::ZEITLINIE_ARBEIT_MAX_BYTES,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| -> Result<Result<Vorbereitung, Fehler>, String> {
                Ok((|| {
                    if schein.soll_abbrechen() {
                        return Err((ErrorCode::Verworfen, "Klangladen wurde abgebrochen".into()));
                    }
                    pruefe_absicht(&zustand, adresse, absicht)?;
                    if !super::super::projekte::name_erlaubt(&name) {
                        return Err(schlecht("Projektname ist nicht erlaubt"));
                    }
                    let stand = super::super::projekte::lies_kanonisch_in(
                        &super::super::projekte::ordner(),
                        &name,
                    )
                    .map_err(schlecht)?
                    .ok_or_else(|| schlecht(format!("Projekt {name} gibt es nicht")))?;
                    let mut projekt = stand.projekt;
                    // Die Musterwahl überstimmt den Dateistand auch hier, und zwar vor dem Klang: Das Tempo, mit dem er
                    // entsteht, gehört dem Muster, das gleich spielt.
                    zustand
                        .geraete_folger
                        .wahl_anwenden(adresse.index(), &name, &mut projekt, deck)
                        .map_err(schlecht)?;
                    let mut klang = klangstand(&projekt, deck, auftrag.rate)?;
                    // Die Aufnahmen laden neben allem Weiteren her.
                    let bisher = zustand.geraete_folger.herkunft(adresse.index());
                    let im_selben_stueck = bisher.is_some_and(|(alt, _)| alt == name);
                    klangbank::lade_fuer(adresse.index(), &klang.baenke, im_selben_stueck);
                    klang.herkunft = Some((name.clone(), projekt.edit_revision));
                    setze_transport(&mut projekt, deck, auftrag.spielen)?;
                    let mut plan =
                        super::zeitlinie_aus_projekt(&name, &projekt, deck, ab_takt, auftrag.rate)?;
                    plan.revision = Some(stand.revision);
                    let _ = super::routing_fuer_zeitlinie(&plan)?;
                    Ok(Vorbereitung { plan, klang })
                })())
            },
        )
        .await;
    let mut vorbereitet = match laden {
        Ok(Ok(v)) => v,
        Ok(Err((c, m))) => return fehler(id, c, m),
        Err(e) => {
            return fehler(
                id,
                ErrorCode::LadeFehler,
                format!("Klangvorbereitung fehlgeschlagen: {e}"),
            );
        }
    };
    // Die Spuren des Klangs zählen zur Gesamtgrenze aller Sequenzer — geprüft, bevor eine
    // Samplerarbeit beginnt oder etwas gesendet wird.
    if let Err(grund) = state.pruefe_spuren_gesamt(adresse, usize::from(vorbereitet.klang.stimmen))
    {
        return fehler(id, ErrorCode::BadRequest, grund);
    }
    let mut hinweise = vorbereitet.klang.hinweise.clone();
    let vorher = hinweise.len();
    let clips = match clips_vorbereiten(
        state,
        id,
        adresse,
        &vorbereitet.klang,
        absicht,
        &mut hinweise,
    )
    .await
    {
        Ok(clips) => clips,
        Err(absage) => return *absage,
    };
    vorbereitet.klang.stille = hinweise[vorher..].to_vec();
    let zustand = Arc::clone(state);
    // Was die Übergabe ergeben hat, steht in dieser Ablage und nicht in der Antwort des Haushalts: Der fragt seinen
    // Schein nach gelungener Arbeit noch einmal (`Broker::ausfuehren`) und meldet dann „abgebrochen“ — hinter
    // ersetztem Klang und freigegebener Zeitlinie (siehe [`antwort_der_uebergabe`]).
    let ablage: Arc<std::sync::Mutex<Option<Uebergabe>>> = Arc::default();
    let ergebnis = Arc::clone(&ablage);
    let geschaltet = state
        .ressourcen()
        .ausfuehren(
            crate::ressourcen::Bedarf {
                klasse: super::ZEITLINIE_KLASSE,
                cpu_einheiten: 1,
                io_einheiten: 0,
                bytes_spitze: super::ZEITLINIE_ARBEIT_MAX_BYTES,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| -> Result<(), String> {
                let uebergabe = uebernehme_und_schalte(
                    &zustand,
                    deck,
                    vorbereitet,
                    clips,
                    absicht,
                    auftrag,
                    &|| schein.soll_abbrechen(),
                );
                *ergebnis.lock().unwrap_or_else(|gift| gift.into_inner()) = Some(uebergabe);
                Ok(())
            },
        )
        .await;
    let uebergabe = ablage
        .lock()
        .unwrap_or_else(|gift| gift.into_inner())
        .take();
    let antwort = antwort_der_uebergabe(uebergabe, geschaltet.map_err(|e| e.to_string()));
    if antwort.is_ok() {
        // Wurde das Projekt geschrieben, während dieser Klang lud, fehlt ihm die jüngste Aufnahme.
        super::geraete_folger::wende_material_an(
            state,
            &super::super::projekte::ordner(),
            adresse.index(),
            deck,
            &projektname,
        )
        .await;
    }
    match antwort {
        Ok(a) => Event::SeqZeitlinie {
            id,
            transport_revision: 0,
            session_id: None,
            projekt: None,
            revision: a.revision,
            muster: a.muster,
            stream_epoche: a.stream_epoche,
            zeitlinien_epoche: Some(a.zeitlinien_epoche),
            aktiv: true,
            spielend: a.spielend,
            adresse: super::ereignisadresse(deck),
            quelle: a.quelle,
            spuren: a.spuren,
            ereignisse: a.ereignisse,
            stand: a.stand,
            folgen: false,
            hinweise,
            wartend: None,
            wartet: false,
            rest_takte: None,
        },
        Err((c, m)) => fehler(id, c, m),
    }
}

type Uebergabe = Result<super::Zeitlinienantwort, Fehler>;

/// Die Antwort folgt dem, was geschehen ist — nicht dem Haushalt.
///
/// `uebergabe` ist das Ergebnis von [`uebernehme_und_schalte`], sobald sie gelaufen ist. Der Haushalt kann
/// „abgebrochen“ melden, obwohl die Übergabe geschehen ist (er fragt den Schein nach der Arbeit noch einmal).
fn antwort_der_uebergabe<T>(
    uebergabe: Option<Result<T, Fehler>>,
    haushalt: Result<(), String>,
) -> Result<T, Fehler> {
    match (uebergabe, haushalt) {
        (Some(ergebnis), _) => ergebnis,
        (None, Err(grund)) => Err((
            ErrorCode::LadeFehler,
            format!("Klangaktivierung fehlgeschlagen: {grund}"),
        )),
        (None, Ok(())) => Err((
            ErrorCode::LadeFehler,
            "Klangaktivierung fehlgeschlagen: Die Übergabe hat kein Ergebnis hinterlassen".into(),
        )),
    }
}

/// Der Messtest „keine Bedienung erzeugt im Callback einen Schub“.
#[cfg(test)]
#[path = "callback_glatt_tests.rs"]
mod callback_glatt_tests;

/// Der Vergleich „was live klingt, ist die WAV“ über den ganzen Live-Weg, mit Schleife und Startstelle.
#[cfg(test)]
#[path = "live_export_tests.rs"]
mod live_export_tests;

/// Ein Klicktitel am Stück, am Ton gemessen.
#[cfg(test)]
#[path = "deckstueck_tests.rs"]
mod deckstueck_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::planung::CallbackPayload;

    fn projekt() -> Project {
        crate::projekt::migration::migrate(
            &serde_json::json!({
                "bpm":120.0,"laeuft":false,"stimmen":4,
                "muster":[[true],[],[],[true]]
            }),
            "seq-klangladen-test",
        )
        .unwrap()
    }

    fn leere_clips() -> Vec<Option<slices::VorbereiteterSlice>> {
        std::iter::repeat_with(|| None)
            .take(crate::audio::MAX_STIMMEN)
            .collect()
    }

    #[test]
    fn spielen_override_erzeugt_ereignisse_aus_einem_gespeichert_pausierten_plan() {
        let original = projekt();
        assert!(!original.global_sequencer.as_ref().unwrap().state.playing);
        for (spielen, ereignisse) in [(None, false), (Some(true), true), (Some(false), false)] {
            let mut laufzeit = original.clone();
            setze_transport(&mut laufzeit, None, spielen).unwrap();
            let mut plan =
                super::super::zeitlinie_aus_projekt("test", &laufzeit, None, None, 48_000).unwrap();
            assert_eq!(plan.spielend, ereignisse);
            let mut payload = CallbackPayload::with_capacity(64);
            plan.planer.plan_block(0, 256, &mut payload).unwrap();
            assert_eq!(!payload.events().is_empty(), ereignisse);
            assert_eq!(plan.planer.project_frame() > 0, ereignisse);
        }
        assert!(
            !original.global_sequencer.unwrap().state.playing,
            "Transport schreibt kein Projekt um"
        );
    }

    #[test]
    fn eigentuemerreihenfolge_behaelt_deaktivierte_stimmen_und_ueberspringt_audio() {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({
                "decks":[{"deck":"a","inhalt":"sequenzer","sequenzer":{
                    "bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[],[],[],[true]]
                }}]
            }),
            "seq-klangladen-deck",
        )
        .unwrap();
        let erste = p.decks[0].track_ids[0].clone();
        p.tracks.iter_mut().find(|t| t.id == erste).unwrap().enabled = false;
        let mut audio = p.tracks.iter().find(|t| t.id == erste).unwrap().clone();
        audio.id = crate::projekt::ObjectId("audio-neben-instrument".into());
        audio.content = TrackContent::Audio;
        let audio_id = audio.id.clone();
        p.tracks.push(audio);
        p.decks[0].track_ids.insert(0, audio_id);
        p.tracks.reverse();
        p.validate().unwrap();
        let tracks = besitzerspuren(&p, Some(DeckId::A)).unwrap();
        assert_eq!(tracks[0].id, erste);
        assert!(!tracks[0].enabled);
        let plan =
            super::super::zeitlinie_aus_projekt("test", &p, Some(DeckId::A), None, 48_000).unwrap();
        assert_eq!(plan.routen.len(), 3);
        assert_eq!(plan.routen[0].1.index(), 1);
        assert_eq!(plan.routen[2].1, Stimme::Bass);
        let klang = klangstand(&p, Some(DeckId::A), 48_000).unwrap();
        assert_eq!(klang.klaenge[3].stimme, Stimme::Bass);
        assert_eq!(klang.stimmen, 4);
    }

    #[test]
    fn klangstapel_restauriert_parameter_kanal_und_pads_ohne_transportreset() {
        let (s, mut ring) = super::super::tests::zustand_mit_ring(2048);
        let mut p = projekt();
        let TrackContent::Instrument { instrument } = &mut p.tracks[3].content else {
            panic!("Instrument");
        };
        instrument.name = "acid".into();
        instrument
            .parameters
            .insert("guete".into(), serde_json::json!(6.5));
        instrument
            .parameters
            .insert("sampleTonhoehe".into(), serde_json::json!(-3.25));
        p.tracks[3].channel.gain_db = -13.0;
        p.tracks[3].channel.filter.position = -0.4;
        p.tracks[3].channel.effect_send = 0.37;
        s.spiegle(|m| {
            m.master_gain_db = -9.0;
            m.seq_gain_db = -24.0;
        });
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        uebernehme(
            &s,
            Seqadresse::Global,
            klangstand(&p, None, 48_000).unwrap(),
            leere_clips(),
            absicht,
            auftrag,
            None,
        )
        .unwrap();
        let (arten, werte, _) = s.seq(Seqadresse::Global).seq_klangstand();
        assert_eq!(arten[3], Klangart::Acid);
        assert_eq!(werte[3][KlangParam::Guete.index()], 6.5);
        let mix = s.mischung();
        assert_eq!(
            mix.master_gain_db, -9.0,
            "Klangladen verändert keine Pultkanäle"
        );
        assert_eq!(
            mix.seq_gain_db, -24.0,
            "und nicht den Hörpegel: Das Stück öffnet so laut wie das vorige"
        );
        assert_eq!(mix.seq_stimme_gain_db[3], -13.0);
        assert_eq!(mix.seq_stimme_filter[3], -0.4);
        assert_eq!(mix.seq_stimme_send[3], 0.37);
        assert_eq!(mix.seq_clip_tonhoehe[3], -3.25);
        let mut pads = 0;
        let mut parameter = false;
        let mut gestimmt = false;
        while let Ok(b) = ring.pop() {
            assert!(
                !matches!(
                    b,
                    AudioBefehl::Seq(
                        _,
                        SeqBefehl::Start | SeqBefehl::Stop | SeqBefehl::AlleNotenAus
                    )
                ),
                "Klangladen beendet keine laufenden Noten pauschal"
            );
            if matches!(b, AudioBefehl::Seq(_, SeqBefehl::Clip(_, None))) {
                pads += 1;
            }
            if matches!(b, AudioBefehl::Seq(_, SeqBefehl::KlangParam(Stimme::Bass, KlangParam::Guete, v)) if v == 6.5)
            {
                parameter = true;
            }
            if matches!(b, AudioBefehl::Seq(_, SeqBefehl::ClipTonhoehe(Stimme::Bass, v)) if v == -3.25)
            {
                gestimmt = true;
            }
        }
        assert_eq!(pads, crate::audio::MAX_STIMMEN);
        assert!(parameter);
        assert!(gestimmt);
    }

    /// Ein kleines Projekt nach einem breiten bläht sich nicht auf: Nach 64 Stimmen
    /// setzt das Aktivieren eines 16er-Projekts die Spurbreite zurück, und der Abzug,
    /// aus dem die Oberfläche den Klang übernimmt, trägt 16 Spuren statt 64.
    #[test]
    fn aktivieren_setzt_die_spurbreite_auf_das_projekt() {
        let (s, mut ring) = super::super::tests::zustand_mit_ring(1 << 15);
        let breit = crate::projekt::migration::migrate(
            &serde_json::json!({"bpm":120.0,"laeuft":false,"stimmen":64,
                "muster":vec![vec![true]; 64]}),
            "seq-klangladen-breit",
        )
        .unwrap();
        let aktiviere = |p: &Project| {
            let absicht = reserviere(&s, Seqadresse::Global);
            let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
            uebernehme(
                &s,
                Seqadresse::Global,
                klangstand(p, None, 48_000).unwrap(),
                leere_clips(),
                absicht,
                auftrag,
                None,
            )
            .unwrap();
        };
        aktiviere(&breit);
        while ring.pop().is_ok() {}
        assert_eq!(s.seq(Seqadresse::Global).seq_breite(), 64);
        aktiviere(&projekt());
        while ring.pop().is_ok() {}
        assert_eq!(
            s.seq(Seqadresse::Global).seq_breite(),
            crate::audio::ALT_SPURBREITE,
            "die Breite des Projekts (mindestens die Altbreite), nicht die des vorigen"
        );
        let abzug = crate::server::seq_projekt::projekt_aus_spiegel(
            &s,
            Seqadresse::Global,
            "Abzug",
            "eins",
        )
        .unwrap();
        assert_eq!(
            abzug.global_sequencer.as_ref().unwrap().track_ids.len(),
            crate::audio::ALT_SPURBREITE
        );
        assert_eq!(
            abzug.noetige_schema_version(),
            crate::projekt::SCHEMA_VERSION
        );
    }

    #[test]
    fn voller_ring_und_neuere_padwahl_lassen_den_klangspiegel_unveraendert() {
        for ersetzt in [false, true] {
            let (s, mut ring) = super::super::tests::zustand_mit_ring(2);
            let absicht = reserviere(&s, Seqadresse::Global);
            let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
            let vorher = s.seq(Seqadresse::Global).seq_klangstand();
            if ersetzt {
                s.seq(Seqadresse::Global)
                    .neue_seq_clip_generation(Stimme::Kick);
            }
            let e = uebernehme(
                &s,
                Seqadresse::Global,
                klangstand(&projekt(), None, 48_000).unwrap(),
                leere_clips(),
                absicht,
                auftrag,
                None,
            );
            assert!(e.is_err());
            assert_eq!(s.seq(Seqadresse::Global).seq_klangstand(), vorher);
            assert!(
                ring.pop().is_err(),
                "Ein unvollständiger Stapel darf nicht gesendet werden"
            );
        }
    }

    #[test]
    fn ungueltige_spaete_stimme_wird_vor_jeder_mutation_abgewiesen() {
        let (s, mut ring) = super::super::tests::zustand_mit_ring(2048);
        let vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let mut p = projekt();
        let TrackContent::Instrument { instrument } = &mut p.tracks.last_mut().unwrap().content
        else {
            panic!("Instrument");
        };
        instrument
            .parameters
            .insert("guete".into(), serde_json::json!("keine Zahl"));
        // Der strenge Kern sagt ab; der Klangvertrag lädt die Spur mit der Vorgabe und
        // einem Hinweis.
        assert!(klangstand_streng(&p, None, 48_000).is_err());
        let klang = klangstand(&p, None, 48_000).expect("eine Spur macht das Projekt nicht stumm");
        assert_eq!(klang.hinweise.len(), 1, "{:?}", klang.hinweise);
        assert!(
            klang.hinweise[0].starts_with("Spur 4:"),
            "{:?}",
            klang.hinweise
        );
        // Was das Ganze betrifft, bleibt eine Absage — vor jeder Mutation.
        p.global_sequencer.as_mut().unwrap().state.gain_db = 3.0;
        assert!(klangstand(&p, None, 48_000).is_err());
        assert_eq!(s.seq(Seqadresse::Global).seq_klangstand(), vorher);
        assert!(ring.pop().is_err());
    }

    #[test]
    fn laufender_legacy_sequenzer_wird_nicht_durch_laden_abgewuergt() {
        let (s, mut ring) = super::super::tests::zustand_mit_ring(2048);
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        s.audio()
            .as_ref()
            .unwrap()
            .telemetrie()
            .seq_laeuft
            .store(true, Ordering::Relaxed);
        assert!(
            uebernehme(
                &s,
                Seqadresse::Global,
                klangstand(&projekt(), None, 48_000).unwrap(),
                leere_clips(),
                absicht,
                auftrag,
                None
            )
            .is_err()
        );
        assert!(ring.pop().is_err());
    }

    /// Ein Projekt, dessen Klang sich vom Startklang unterscheiden kann: Acid auf der vierten Stimme, mit eigener
    /// Güte und eigenem Kanalpegel.
    fn anderes_projekt(spielen: bool) -> Project {
        let mut p = projekt();
        let TrackContent::Instrument { instrument } = &mut p.tracks[3].content else {
            panic!("Instrument");
        };
        instrument.name = "acid".into();
        instrument
            .parameters
            .insert("guete".into(), serde_json::json!(6.5));
        p.tracks[3].channel.gain_db = -13.0;
        setze_transport(&mut p, None, Some(spielen)).unwrap();
        p
    }

    fn vorbereitung(p: &Project) -> Vorbereitung {
        Vorbereitung {
            plan: super::super::zeitlinie_aus_projekt("test", p, None, None, 48_000).unwrap(),
            klang: klangstand(p, None, 48_000).unwrap(),
        }
    }

    fn seq_befehle(ring: &mut rtrb::Consumer<AudioBefehl>) -> usize {
        let mut n = 0;
        while let Ok(b) = ring.pop() {
            if matches!(b, AudioBefehl::Seq(..)) {
                n += 1;
            }
        }
        n
    }

    /// Rot mit `HADES_MUTANT=klang_vor_plan`: Der Spiegel trägt Acid, im Ring stehen die Klangbefehle.
    /// Kontrolle ist der Erfolgsfall darunter — dieselbe Vorbereitung ersetzt den Klang wirklich.
    #[test]
    fn ein_ueberholter_plan_laesst_klang_spiegel_und_ring_wie_sie_waren() {
        let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(4096);
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        s.audio()
            .as_ref()
            .unwrap()
            .deaktiviere_ereignisplanung(super::super::ereignisadresse(None))
            .expect("der Stopp während des Ladens wird angenommen");
        let vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let pegel_vorher = s.mischung().seq_stimme_gain_db[3];
        let antwort = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| false,
        );
        match antwort {
            Err((ErrorCode::Verworfen, text)) => {
                assert!(
                    text.contains("überholt") || text.contains("ueberholt"),
                    "{text}"
                )
            }
            Err((_, text)) => panic!("falsche Absage: {text}"),
            Ok(_) => panic!("ein überholter Auftrag darf nicht aktivieren"),
        }
        assert_eq!(
            s.seq(Seqadresse::Global).seq_klangstand(),
            vorher,
            "die Absage lautet error — dann darf der Klangspiegel nicht ersetzt sein"
        );
        assert_eq!(s.mischung().seq_stimme_gain_db[3], pegel_vorher);
        assert_eq!(
            seq_befehle(&mut ring),
            0,
            "kein Klangbefehl darf den Callback erreichen, wenn die Zeitlinie abgesagt ist"
        );
    }

    /// Der Erfolgsfall und die Kontrolle zu den Absagen: Dieselbe Vorbereitung ersetzt Klang und Spiegel, und
    /// die Freigabe des Plans steht als letztes im Ring — hinter jedem Klangbefehl, damit der erste Ton mit dem
    /// neuen Klang fällt. Der Träger der Freigabe ist `Zeitmarke(0)` (`Sendekern::plan_freigeben`).
    #[test]
    fn klang_und_planfreigabe_gehen_als_ein_zug_der_klang_zuerst() {
        let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(4096);
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        let antwort = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| false,
        )
        .unwrap_or_else(|(_, text)| panic!("Klang und Zeitlinie werden übernommen: {text}"));
        assert!(antwort.spielend);
        assert!(antwort.zeitlinien_epoche > 0);
        // Kontrolle zu `bleibt_der_zug_hinter_der_installation_aus_luegt_danach_nichts`: Hier hält der Dienst sie.
        assert!(
            s.audio()
                .as_ref()
                .unwrap()
                .plant_an(super::super::ereignisadresse(None))
        );
        let (arten, werte, _) = s.seq(Seqadresse::Global).seq_klangstand();
        assert_eq!(arten[3], Klangart::Acid);
        assert_eq!(werte[3][KlangParam::Guete.index()], 6.5);
        assert_eq!(s.mischung().seq_stimme_gain_db[3], -13.0);
        let mut alle = Vec::new();
        while let Ok(b) = ring.pop() {
            alle.push(b);
        }
        // So viele Befehle liegen vor der Freigabe (der Callback holt 32 je Block).
        eprintln!(
            "Klangladen mit vier Stimmen: {} Befehle im Ring, die Planfreigabe ist der letzte",
            alle.len()
        );
        assert!(
            alle.iter()
                .any(|b| matches!(b, AudioBefehl::Seq(_, SeqBefehl::KlangSatz(..))))
        );
        assert!(
            matches!(alle.last(), Some(AudioBefehl::Zeitmarke(0))),
            "die Planfreigabe steht hinter dem ganzen Klangstapel"
        );
    }

    /// Ein Stück wechseln, und nichts springt: Jedes trägt seinen Regler in der Datei, keines stellt ihn. Nur ein
    /// Programm, das noch keinen kennt, nimmt einmal den des ersten Stücks; danach steht er fest.
    #[test]
    fn ein_stueck_stellt_den_hoerpegel_nur_solange_keiner_bekannt_ist() {
        for (bekannt, soll) in [(true, -24.0f32), (false, -30.0)] {
            let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(4096);
            s.spiegle(|m| m.seq_gain_db = -24.0);
            if !bekannt {
                s.hoerpegel.kennt_noch_keinen();
            }
            let mut p = anderes_projekt(true);
            p.global_sequencer.as_mut().unwrap().state.gain_db = -30.0;
            let absicht = reserviere(&s, Seqadresse::Global);
            let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
            uebernehme_und_schalte(
                &s,
                None,
                vorbereitung(&p),
                leere_clips(),
                absicht,
                auftrag,
                &|| false,
            )
            .unwrap_or_else(|(_, text)| panic!("bekannt {bekannt}: {text}"));
            assert_eq!(s.mischung().seq_gain_db, soll, "bekannt {bekannt}");
            let mut regler = Vec::new();
            while let Ok(b) = ring.pop() {
                if let AudioBefehl::Seq(_, SeqBefehl::GainDb(db)) = b {
                    regler.push(db);
                }
            }
            let erwartet = if bekannt { Vec::new() } else { vec![-30.0] };
            assert_eq!(regler, erwartet, "bekannt {bekannt}: am Ring");
            assert_eq!(
                s.hoerpegel.vom_stueck(Seqadresse::Global, -3.0),
                None,
                "das nächste Stück stellt ihn nicht mehr"
            );
        }
    }

    fn setze_zwischenruf(haken: impl Fn(&AppState, &crate::audio::AudioHandle) + 'static) {
        ZWISCHEN_DEN_HAELFTEN.with(|h| *h.borrow_mut() = Some(Box::new(haken)));
    }

    fn loesche_zwischenruf() {
        ZWISCHEN_DEN_HAELFTEN.with(|h| *h.borrow_mut() = None);
    }

    /// Trägt in den Stand der globalen Adresse ein, dass dort eine Zeitlinie spielt — am laufenden Stream, mit der
    /// genannten Zeitlinienepoche, gestartet von Sitzung 42 aus dem Projekt „Bass“.
    fn melde_spielend(s: &AppState, zeitlinien_epoche: u32) {
        let stand = s.audio().as_ref().unwrap().ereignisstand().unwrap();
        s.melde_seq_zeitlinie(
            Event::SeqZeitlinie {
                id: 7,
                transport_revision: 0,
                session_id: None,
                projekt: None,
                revision: Some("dateistand".into()),
                muster: Some("muster:1".into()),
                stream_epoche: stand.stream_epoche,
                zeitlinien_epoche: Some(zeitlinien_epoche),
                aktiv: true,
                spielend: true,
                adresse: 255,
                quelle: "globalSequencer",
                spuren: 4,
                ereignisse: 9,
                stand: stand.into(),
                folgen: false,
                hinweise: Vec::new(),
                wartend: None,
                wartet: false,
                rest_takte: None,
            },
            42,
            Some("Bass".into()),
        );
    }

    fn stand_der_globalen_adresse(s: &AppState) -> serde_json::Value {
        serde_json::to_value(&s.seq_zeitlinien_abonnieren().borrow()[0]).unwrap()
    }

    /// Kein Platz für Stapel und Freigabe: abgesagt wird, bevor die laufende Zeitlinie ersetzt ist. An der
    /// Adresse läuft wirklich eine Zeitlinie — installiert und freigegeben. Das Klangladen darüber findet keinen
    /// Platz für seinen Zug: Die Antwort lautet `error`, der Klang ist unverändert, kein Klangbefehl steht im Ring
    /// — und die laufende Zeitlinie steht noch beim Dienst, der Stand sagt weiter `spielend`.
    #[test]
    fn kein_platz_sagt_ab_bevor_die_laufende_zeitlinie_ersetzt_wird() {
        let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(64);
        let ziel = super::super::ereignisadresse(None);
        let erster = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        let laufende = vorbereitung(&anderes_projekt(true)).plan;
        let routing = super::super::routing_fuer_zeitlinie(&laufende).unwrap();
        let epoche = s
            .audio()
            .as_ref()
            .unwrap()
            .aktiviere_ereignisplanung_mit_nummer(ziel, laufende.planer, routing, erster.audio)
            .expect("die erste Zeitlinie wird installiert und freigegeben");
        melde_spielend(&s, epoche);
        assert!(s.audio().as_ref().unwrap().plant_an(ziel));
        let stand_vorher = stand_der_globalen_adresse(&s);
        assert_eq!(stand_vorher["spielend"], true, "{stand_vorher}");

        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        let vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let antwort = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| false,
        );
        match antwort {
            Err((ErrorCode::Ueberlastet, text)) => assert!(
                !text.contains("keine Zeitlinie mehr"),
                "die Absage fiel vor der Installation: {text}"
            ),
            Err((_, text)) => panic!("falsche Absage: {text}"),
            Ok(_) => panic!("ohne Platz für den Zug darf nichts aktiviert werden"),
        }
        assert_eq!(s.seq(Seqadresse::Global).seq_klangstand(), vorher);
        assert_eq!(
            seq_befehle(&mut ring),
            0,
            "weder ein Teil des Stapels noch seine Freigabe dürfen im Ring stehen"
        );
        assert!(
            s.audio().as_ref().unwrap().plant_an(ziel),
            "die laufende Zeitlinie steht noch beim Dienst"
        );
        assert_eq!(
            stand_der_globalen_adresse(&s),
            stand_vorher,
            "der Stand der Adresse bleibt Byte für Byte"
        );
    }

    /// Zwischen der Installation beim Dienst und dem Zug in den Ring registriert eine andere Sitzung eine Padwahl
    /// (was die Empfangsschleife bei `seqClip` tut).
    ///
    /// Die Übergabe gelingt, und die Padwahl gewinnt danach: Ihre Absicht bleibt die jüngste der Stimme. Rot mit
    /// `HADES_MUTANT=absicht_nach_installation`.
    #[test]
    fn eine_padwahl_im_handschlag_sagt_die_uebergabe_nicht_mehr_ab() {
        let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(4096);
        let ziel = super::super::ereignisadresse(None);
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        melde_spielend(&s, 0);
        let padwahl = std::rc::Rc::new(std::cell::Cell::new(0u64));
        let gemerkt = std::rc::Rc::clone(&padwahl);
        setze_zwischenruf(move |state, _| {
            gemerkt.set(
                state
                    .seq(Seqadresse::Global)
                    .neue_seq_clip_generation(Stimme::Kick),
            );
        });
        let antwort = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| false,
        );
        loesche_zwischenruf();
        assert_ne!(
            padwahl.get(),
            0,
            "der Zwischenruf lief zwischen den Hälften — sonst prüfte dieser Test nichts"
        );
        let antwort = antwort.unwrap_or_else(|(_, text)| {
            panic!("eine Padwahl im Handschlag darf die Übergabe nicht absagen: {text}")
        });
        assert!(antwort.spielend);
        assert!(s.audio().as_ref().unwrap().plant_an(ziel));
        let (arten, ..) = s.seq(Seqadresse::Global).seq_klangstand();
        assert_eq!(arten[3], Klangart::Acid);
        let mut letzter = None;
        while let Ok(b) = ring.pop() {
            letzter = Some(b);
        }
        assert!(
            matches!(letzter, Some(AudioBefehl::Zeitmarke(0))),
            "die Planfreigabe steht hinter dem Klangstapel im Ring"
        );
        assert_eq!(
            s.seq(Seqadresse::Global).seq_clip_generation(Stimme::Kick),
            padwahl.get(),
            "die Padwahl ist nicht verloren: Ihre Absicht ist die jüngste, ihr Befehl gewinnt danach"
        );
        assert_eq!(stand_der_globalen_adresse(&s)["spielend"], true);
    }

    /// Bleibt der Zug hinter der Installation aus, lügt danach nichts: Der Stand der
    /// Adresse sagt allen Sitzungen „aus“, mit Ursprung Engine, und der Text der Absage
    /// nennt es.
    #[test]
    fn bleibt_der_zug_hinter_der_installation_aus_luegt_danach_nichts() {
        let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(4096);
        let ziel = super::super::ereignisadresse(None);
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        melde_spielend(&s, 0);
        let vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let gefuellt = std::rc::Rc::new(std::cell::Cell::new(0usize));
        let gemerkt = std::rc::Rc::clone(&gefuellt);
        setze_zwischenruf(move |_, audio| {
            let mut angenommen = 0;
            for _ in 0..8192 {
                if !audio.sende(AudioBefehl::TestTon(false)) {
                    break;
                }
                angenommen += 1;
            }
            gemerkt.set(angenommen);
        });
        let antwort = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| false,
        );
        loesche_zwischenruf();
        assert!(
            gefuellt.get() > 0 && gefuellt.get() < 8192,
            "der Ring lief zwischen den Hälften voll ({} Befehle)",
            gefuellt.get()
        );
        match antwort {
            Err((ErrorCode::Ueberlastet, text)) => assert!(
                text.contains("keine Zeitlinie mehr"),
                "die Absage nennt, dass die Zeitlinie der Adresse nicht mehr spielt: {text}"
            ),
            Err((_, text)) => panic!("falsche Absage: {text}"),
            Ok(_) => panic!("ohne Platz für den Zug darf nichts aktiviert werden"),
        }
        assert_eq!(s.seq(Seqadresse::Global).seq_klangstand(), vorher);
        assert_eq!(
            seq_befehle(&mut ring),
            0,
            "kein Klangbefehl darf den Callback erreichen"
        );
        assert!(
            !s.audio().as_ref().unwrap().plant_an(ziel),
            "der Dienst hält die nie freigegebene Zeitlinie nicht fest"
        );
        let stand = stand_der_globalen_adresse(&s);
        assert_eq!(stand["aktiv"], false, "{stand}");
        assert_eq!(stand["spielend"], false, "{stand}");
        assert_eq!(stand["quelle"], "aus", "{stand}");
        assert_eq!(stand["sessionId"], 0, "Ursprung Engine: {stand}");
        assert_eq!(stand["id"], 0, "{stand}");
        assert_eq!(
            stand["projekt"], "Bass",
            "das Projekt bleibt gebunden: {stand}"
        );
        assert_eq!(stand["transportRevision"], 2, "{stand}");
    }

    /// Die Antwort folgt der Übergabe, nicht dem Haushalt: Der Haushalt fragt seinen Schein nach gelungener
    /// Arbeit noch einmal und meldet dann „abgebrochen“. Ist die Übergabe geschehen, bleibt die Antwort ihr Ergebnis.
    /// Kontrollen: Eine Absage der Übergabe bleibt eine Absage, auch wenn der Haushalt zufrieden ist.
    #[test]
    fn die_antwort_folgt_der_uebergabe_nicht_dem_haushalt() {
        assert!(matches!(
            antwort_der_uebergabe(Some(Ok(7u8)), Err("abgebrochen".into())),
            Ok(7)
        ));
        assert!(matches!(
            antwort_der_uebergabe(Some(Err::<u8, _>(voll())), Ok(())),
            Err((ErrorCode::Ueberlastet, _))
        ));
        assert!(matches!(
            antwort_der_uebergabe::<u8>(None, Err("abgebrochen".into())),
            Err((ErrorCode::LadeFehler, text)) if text.contains("abgebrochen")
        ));
    }

    /// Abgebrochen wird vor der Übergabe oder gar nicht. Ein Schein, der schon abgebrochen ist, ändert nichts;
    /// einer, der erst während der Übergabe abbricht, kommt zu spät.
    #[test]
    fn ein_abbruch_nach_dem_ersten_blick_kommt_zu_spaet_und_luegt_nicht() {
        let (s, mut ring, _planung) = super::super::tests::zustand_mit_planung(4096);
        let vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        let frueh = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| true,
        );
        assert!(matches!(frueh, Err((ErrorCode::Verworfen, _))));
        assert_eq!(s.seq(Seqadresse::Global).seq_klangstand(), vorher);
        assert_eq!(seq_befehle(&mut ring), 0);

        let blicke = std::cell::Cell::new(0u32);
        let spaet = uebernehme_und_schalte(
            &s,
            None,
            vorbereitung(&anderes_projekt(true)),
            leere_clips(),
            absicht,
            auftrag,
            &|| {
                blicke.set(blicke.get() + 1);
                blicke.get() > 1
            },
        );
        let ersetzt = s.seq(Seqadresse::Global).seq_klangstand() != vorher;
        assert_eq!(
            spaet.is_ok(),
            ersetzt,
            "Antwort und Klang müssen dasselbe sagen: error heisst unverändert, Erfolg heisst ersetzt"
        );
        assert!(ersetzt, "nach dem ersten Blick wird nicht mehr abgebrochen");
    }

    /// Der Gerätewechsel zwischen den zwei Hälften: Die Zeitlinie ist beim Dienst des alten Streams schon
    /// vorbereitet, dann wechselt das Ausgabegerät. Die zweite Hälfte sagt ab, ohne den Klang anzufassen.
    ///
    /// Der Test ruft die zweite Hälfte über die Testhülle `uebernehme` und hält die zweite Sicherung fest:
    /// Vorprüfung und Griff weisen den Auftrag eines ersetzten Streams ab, jede für sich.
    #[test]
    fn ein_geraetewechsel_zwischen_plan_und_klang_laesst_den_klang_wie_er_war() {
        let (s, mut alter_ring, _alte_planung) = super::super::tests::zustand_mit_planung(4096);
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        let Vorbereitung { plan, klang } = vorbereitung(&anderes_projekt(true));
        let ziel = super::super::ereignisadresse(None);
        let routing = super::super::routing_fuer_zeitlinie(&plan).unwrap();
        let epoche = s
            .audio()
            .as_ref()
            .unwrap()
            .bereite_ereignisplanung_vor(ziel, plan.planer, routing, auftrag.audio)
            .expect("die erste Hälfte gelingt am alten Stream");
        assert!(epoche > 0);
        let vorher = s.seq(Seqadresse::Global).seq_klangstand();
        let pegel_vorher = s.mischung().seq_stimme_gain_db[3];

        let (neu, mut neuer_ring, _neue_planung) =
            crate::audio::AudioHandle::fuer_test_mit_planung(4096);
        drop(s.tausche_audio(neu));

        let antwort = uebernehme(
            &s,
            Seqadresse::Global,
            klang,
            leere_clips(),
            absicht,
            auftrag,
            Some((ziel, epoche)),
        );
        match antwort {
            Err((ErrorCode::Verworfen, _)) => {}
            Err((_, text)) => panic!("falsche Absage: {text}"),
            Ok(()) => panic!("der Auftrag eines ersetzten Streams darf den Klang nicht ersetzen"),
        }
        assert_eq!(
            s.seq(Seqadresse::Global).seq_klangstand(),
            vorher,
            "die Absage lautet error — dann darf der Klangspiegel nicht ersetzt sein"
        );
        assert_eq!(s.mischung().seq_stimme_gain_db[3], pegel_vorher);
        // Der Griff selbst hält die Freigabe ebenfalls gegen den Stream: auch ohne die Vorprüfung ginge nichts hinaus.
        assert!(matches!(
            s.audio().as_ref().unwrap().sende_alle_und_gib_plan_frei(
                vec![AudioBefehl::TestTon(true)],
                ziel,
                epoche,
                auftrag.audio
            ),
            Err(crate::audio::EreignisFehler::Ueberholt)
        ));
        assert_eq!(seq_befehle(&mut alter_ring), 0);
        assert!(
            neuer_ring.pop().is_err(),
            "kein Befehl und keine Freigabe erreichen den neuen Stream"
        );
    }

    /// Ein Projekt mit vier alten Spuren und einem Kerberos (elf Gerätespuren) dahinter.
    fn projekt_mit_kerberos() -> (Project, String) {
        let mut p = projekt();
        let e = crate::projekt::geraete::tat(
            &mut p,
            &serde_json::json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
            0x4f2a_9c1e,
        )
        .expect("Kerberos angelegt");
        let id = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        (p, id)
    }

    #[test]
    fn eine_geraetespur_laedt_mit_einem_satz_hinter_den_klaengen() {
        let (p, geraet) = projekt_mit_kerberos();
        let klang = klangstand(&p, None, 48_000).expect("die Gerätespuren laden");
        assert_eq!(klang.klaenge.len(), 15);
        assert!(klang.hinweise.is_empty());
        let k = &klang.klaenge[4];
        assert_eq!(
            k.art,
            Klangart::Geraet(crate::audio::geraete::GeraeteStimme::DrumKick)
        );
        let befehle = klangbefehle(Seqadresse::Global, &klang, &leere_clips());
        let letzter_klang = befehle
            .iter()
            .rposition(|b| matches!(b, AudioBefehl::Seq(_, SeqBefehl::KlangSatz(..))))
            .unwrap();
        let saetze: Vec<(usize, &crate::audio::geraete::GeraeteSatz)> = befehle
            .iter()
            .enumerate()
            .filter_map(|(i, b)| match b {
                AudioBefehl::Seq(_, SeqBefehl::GeraetSatz(s)) => Some((i, &**s)),
                _ => None,
            })
            .collect();
        assert_eq!(saetze.len(), 1, "ein Kit, ein Satz");
        assert!(
            saetze[0].0 > letzter_klang,
            "der Satz kommt hinter den Klängen"
        );
        let eintraege = saetze[0].1.gueltige();
        assert_eq!(eintraege.len(), 11);
        let rollen = crate::audio::geraete::GeraeteArt::AnalogDrums.def().rollen;
        for (r, e) in eintraege.iter().enumerate() {
            assert_eq!(e.stimme.index(), 4 + r, "Rolle {r} auf ihrer Stimme");
            assert_eq!(e.art, rollen[r].stimme);
            assert_eq!(
                e.saat,
                crate::projekt::geraete::spursaat(&geraet, r as u8),
                "Spursaat aus Gerät und Rollenindex"
            );
            assert_eq!(
                e.werte,
                crate::audio::geraete::preset(
                    crate::audio::geraete::GeraeteArt::AnalogDrums,
                    "kerberos-grund"
                )
                .unwrap()
                .werte_fuer(rollen[r].rolle)
                .unwrap()
            );
            assert!(e.pegel_db.is_some());
        }
        // Die Kick bekommt einen eigenen Wert: Er steht im Satz.
        let mut q = p.clone();
        crate::projekt::geraete::tat(
            &mut q,
            &serde_json::json!({"tat":"geraetWerte","geraet":geraet,"werte":{"kick":{"kick.tuneHz":61}}}),
            0,
        )
        .unwrap();
        let klang = klangstand(&q, None, 48_000).unwrap();
        let e = klang.klaenge[4].geraet.as_ref().unwrap();
        assert_eq!(e.eintrag.werte[1], 61.0);
        assert_eq!(e.geraet.as_deref(), Some(geraet.as_str()));
    }

    /// `glideMs` an Charon bleibt ein Hinweis.
    #[test]
    fn eine_unbekannte_kennung_laedt_ohne_sie_mit_satz() {
        let (mut p, _) = projekt_mit_kerberos();
        let sauber = klangstand(&p, None, 48_000).unwrap();
        let TrackContent::Instrument { instrument } = &mut p.tracks[5].content else {
            panic!("Instrument");
        };
        instrument
            .parameters
            .insert("snare.gibtsNicht".into(), serde_json::json!(0.5));
        let Err((code, satz)) = klangstand_streng(&p, None, 48_000) else {
            panic!("Kontrolle: der strenge Kern sagt ab");
        };
        assert!(matches!(code, ErrorCode::BadRequest));
        assert!(
            satz.contains("Spur 6") && satz.contains("snare.gibtsNicht"),
            "{satz}"
        );
        let klang = klangstand(&p, None, 48_000).expect("die fremde Kennung lädt nicht mit");
        assert_eq!(klang.hinweise.len(), 1, "{:?}", klang.hinweise);
        assert!(
            klang.hinweise[0].starts_with("Spur 6:")
                && klang.hinweise[0].contains("snare.gibtsNicht"),
            "{:?}",
            klang.hinweise
        );
        assert_eq!(
            klang.klaenge[5].geraet, sauber.klaenge[5].geraet,
            "die Spur lädt wie ohne die Kennung"
        );
        let TrackContent::Instrument { instrument } = &mut p.tracks[5].content else {
            panic!("Instrument");
        };
        instrument.parameters.remove("snare.gibtsNicht");
        instrument
            .parameters
            .insert("guete".into(), serde_json::json!(2.0));
        assert!(klangstand_streng(&p, None, 48_000).is_err());
        let klang = klangstand(&p, None, 48_000).expect("der alte Reglername lädt nicht mit");
        assert_eq!(klang.hinweise.len(), 1, "{:?}", klang.hinweise);
        assert!(klang.hinweise[0].contains("guete"), "{:?}", klang.hinweise);

        let mut c = projekt();
        crate::projekt::geraete::tat(
            &mut c,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            7,
        )
        .unwrap();
        let n = c.tracks.len() - 1;
        let TrackContent::Instrument { instrument } = &mut c.tracks[n].content else {
            panic!("Instrument");
        };
        instrument.glide_ms = 40.0;
        let klang = klangstand(&c, None, 48_000).expect("glideMs ist keine Absage");
        assert_eq!(klang.hinweise.len(), 1, "{:?}", klang.hinweise);
        assert!(klang.hinweise[0].contains("glideMs"));
        assert!(matches!(klang.klaenge[4].modus, StimmenModus::Mono));
    }

    /// Das Klangladen weiß, welche Klangbänke das Stück spielt: die Gitarre erst mit ihrer ersten Note. Den Klang nur zu
    /// lesen, wünscht keine.
    #[test]
    fn das_klangladen_kennt_die_baenke_des_stuecks() {
        use crate::audio::klangbank::{BankKennung, Bankmenge, WUNSCHZETTEL};
        let mut p = projekt();
        crate::projekt::geraete::tat(
            &mut p,
            &serde_json::json!({"tat":"geraetAnlegen","art":"guitar","besitzer":"global"}),
            7,
        )
        .expect("Gitarre angelegt");
        WUNSCHZETTEL.take();
        let baenke = |p: &Project| klangstand(p, None, 48_000).expect("lädt").baenke.stueck;
        assert_eq!(baenke(&p), Bankmenge::default());
        let spur = p.tracks.last().expect("Gerätespur").id.clone();
        let m = p.patterns.iter_mut().find(|m| !m.notes.is_empty());
        let notes = &mut m.expect("ein Muster mit Noten").notes;
        let mut note = notes[0].clone();
        note.id = crate::projekt::ObjectId("note:gitarre".into());
        note.track_id = spur;
        notes.push(note);
        assert!(baenke(&p).iter().eq([BankKennung::Gitarre]));
        assert_eq!(WUNSCHZETTEL.take(), Bankmenge::default());
    }

    /// Das Klangladen merkt sich, welche Gerätestimmen klingen: der Vergleichsstand,
    /// an dem der Folger nach einem Schreiben misst.
    #[test]
    fn das_laden_merkt_die_geraetestimmen_fuer_den_folger() {
        let (s, _ring) = super::super::tests::zustand_mit_ring(4096);
        let (p, _) = projekt_mit_kerberos();
        assert!(s.geraete_folger.geladen(0).is_empty());
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        uebernehme(
            &s,
            Seqadresse::Global,
            klangstand(&p, None, 48_000).unwrap(),
            leere_clips(),
            absicht,
            auftrag,
            None,
        )
        .unwrap();
        let geladen = s.geraete_folger.geladen(0);
        assert_eq!(geladen.len(), 11);
        assert_eq!(geladen[0].spur, p.tracks[4].id);
        let (arten, _, _) = s.seq(Seqadresse::Global).seq_klangstand();
        assert_eq!(
            arten[4],
            Klangart::Geraet(crate::audio::geraete::GeraeteStimme::DrumKick)
        );
    }

    #[test]
    fn eine_stumme_spur_und_ein_alter_regler_machen_das_projekt_nicht_stumm() {
        let (mut p, _) = projekt_mit_kerberos();
        let sauber = klangstand(&p, None, 48_000).unwrap();
        p.tracks[1].channel.mute = true;
        let TrackContent::Instrument { instrument } = &mut p.tracks[6].content else {
            panic!("Instrument");
        };
        instrument
            .parameters
            .insert("abfall".into(), serde_json::json!(0.4));
        assert!(
            klangstand_streng(&p, None, 48_000).is_err(),
            "Kontrolle: der strenge Weg sagt ab"
        );
        let klang = klangstand(&p, None, 48_000).expect("das Projekt lädt");
        assert_eq!(klang.hinweise.len(), 1, "{:?}", klang.hinweise);
        assert!(
            klang.hinweise[0].starts_with("Spur 7:") && klang.hinweise[0].contains("abfall"),
            "{:?}",
            klang.hinweise
        );
        let tor_zu = |k: &Klangstand| {
            k.busse.seq_befehle(120.0).into_iter().any(|b| {
                matches!(
                    b,
                    SeqBefehl::MixMaske {
                        maske: 0b10,
                        was: crate::audio::MixSpurwert::Tor,
                        wert: 0.0,
                    }
                )
            })
        };
        assert!(tor_zu(&klang), "Spur 2 lädt mit geschlossenem Tor");
        assert!(!tor_zu(&sauber), "Kontrolle: ohne Mute steht es offen");
        let pegel = klang.kanalzug.mischung().seq_stimme_gain_db;
        let pegel_sauber = sauber.kanalzug.mischung().seq_stimme_gain_db;
        assert_eq!(klang.klaenge.len(), sauber.klaenge.len());
        for (i, (a, b)) in klang.klaenge.iter().zip(&sauber.klaenge).enumerate() {
            assert_eq!(
                (a.stimme, a.art, a.werte, &a.geraet, &a.preset),
                (b.stimme, b.art, b.werte, &b.geraet, &b.preset),
                "Spur {}",
                i + 1
            );
            assert_eq!(pegel[i], pegel_sauber[i], "Pegel Spur {}", i + 1);
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_fehlendes_sample_laesst_nur_seine_spur_schweigen() {
        let ordner = crate::testordner::Testordner::neu("klangladen-sample-fehlt");
        let da = ordner.join("da.wav");
        let weg = ordner.join("weg.wav");
        let mut w = crate::aufnahme::WavSchreiber::neu_mit_bits(&da, 48_000, 2, 32).unwrap();
        w.schreibe(&[0.25; 8000]).unwrap();
        w.sichere().unwrap();
        drop(w); // offen gilt sie als „wird gerade geschrieben“
        let (s, _ring) = super::super::tests::zustand_mit_ring(4096);
        s.erlaube_wurzel(ordner.to_path_buf());
        let mut p = projekt();
        for (spur, pfad) in [(0, &da), (1, &weg)] {
            let id = crate::projekt::ObjectId(format!("source:{spur}"));
            p.sources.push(crate::projekt::Source {
                id: id.clone(),
                name: format!("Quelle {spur}"),
                location: pfad.display().to_string(),
                previous_locations: Vec::new(),
                format: None,
                fingerprint: None,
                beatgrid: None,
                origin: crate::projekt::SourceOrigin::Imported,
            });
            let TrackContent::Instrument { instrument } = &mut p.tracks[spur].content else {
                panic!("Instrument");
            };
            instrument.sample_source_id = Some(id);
            p.tracks[spur].channel.gain_db = -3.0;
        }
        p.tracks[1].name = "Rassel".into();
        let klang = klangstand(&p, None, 48_000).unwrap();
        let absicht = reserviere(&s, Seqadresse::Global);
        let Err(alt) = super::super::bereite_original_clip_vor(
            &s,
            7,
            Seqadresse::Global,
            Stimme::Snare,
            weg.display().to_string(),
            absicht.clips[1],
        )
        .await
        else {
            panic!("die Datei fehlt");
        };
        assert!(alt.liegt_an_der_datei());

        let mut hinweise = Vec::new();
        let clips = clips_vorbereiten(&s, 7, Seqadresse::Global, &klang, absicht, &mut hinweise)
            .await
            .unwrap_or_else(|_| panic!("ein fehlendes Sample ist keine Absage"));
        assert_eq!(
            hinweise,
            ["Spur 2: „Rassel“ bleibt still. Die Datei „weg.wav“ fehlt."]
        );
        let befehle = klangbefehle(Seqadresse::Global, &klang, &clips);
        let clip = |stimme: Stimme| {
            befehle
                .iter()
                .find_map(|b| match b {
                    AudioBefehl::Seq(_, SeqBefehl::Clip(z, c)) if *z == stimme => Some(c.clone()),
                    _ => None,
                })
                .expect("jede Stimme bekommt ihren Clipbefehl")
        };
        let laut = |c: &crate::decode::GeteilterTrack| {
            (0..c.frames())
                .map(|i| {
                    let (l, r) = c.frame(i);
                    l.abs().max(r.abs())
                })
                .fold(0.0_f32, f32::max)
        };
        assert!(laut(&clip(Stimme::Kick).expect("Spur 1 klingt")) > 0.1);
        let still =
            clip(Stimme::Snare).expect("Spur 2 trägt einen Clip, sonst spielte ihr gebauter Klang");
        assert_eq!(laut(&still), 0.0, "und der ist stumm");
        assert!(clip(Stimme::HiHat).is_none(), "Spur 3 bekommt keinen Clip");

        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        uebernehme(&s, Seqadresse::Global, klang, clips, absicht, auftrag, None).unwrap();
        let (spiegel, _) = super::super::super::seq_projekt::projekt_und_herkunft_aus_spiegel(
            &s,
            Seqadresse::Global,
            "spiegel",
            "x",
        )
        .unwrap();
        let TrackContent::Instrument { instrument } = &spiegel.tracks[1].content else {
            panic!("Instrument");
        };
        let quelle = instrument
            .sample_source_id
            .as_ref()
            .and_then(|id| spiegel.sources.iter().find(|q| &q.id == id))
            .expect("der Spiegel nennt das Sample weiter");
        assert_eq!(quelle.location, weg.display().to_string());
        assert_eq!(spiegel.tracks[1].channel.gain_db, -3.0);
    }

    #[test]
    fn die_herkunft_folgt_nur_dem_gelungenen_klangladen() {
        let (s, _ring) = super::super::tests::zustand_mit_ring(4096);
        use super::super::{Klanglage, klanglage};
        assert_eq!(s.geraete_folger.herkunft(0), None);
        // Eine frische Engine trägt nur ihre Werkvorgabe.
        assert_eq!(
            klanglage(&s, None, "A"),
            Klanglage::Leer,
            "ohne Herkunft lädt die Aktivierung den Klang mit"
        );
        // Was jemand hier von Hand gestellt hat, steht in keiner Datei: nicht ersetzen.
        let (hand, _hand_ring) = super::super::tests::zustand_mit_ring(16);
        hand.seq(Seqadresse::Global)
            .setze_seq_klang(Stimme::Bass, crate::audio::Klangart::Acid);
        assert_eq!(klanglage(&hand, None, "A"), Klanglage::VonHand);
        assert_eq!(
            klanglage(&hand, Some(DeckId::A), "A"),
            Klanglage::Leer,
            "nur die Adresse, an der jemand gestellt hat"
        );
        let mut klang = klangstand(&projekt(), None, 48_000).unwrap();
        klang.herkunft = Some(("A".into(), 3));
        let absicht = reserviere(&s, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).unwrap();
        uebernehme(
            &s,
            Seqadresse::Global,
            klang,
            leere_clips(),
            absicht,
            auftrag,
            None,
        )
        .unwrap();
        assert_eq!(s.geraete_folger.herkunft(0), Some(("A".to_string(), 3)));
        assert_eq!(klanglage(&s, None, "A"), Klanglage::Passt);
        assert_eq!(
            klanglage(&s, None, "B"),
            Klanglage::Fremd,
            "B auf dem Klang von A lädt den Klang mit"
        );
        assert_eq!(
            klanglage(&s, Some(DeckId::A), "B"),
            Klanglage::Leer,
            "jede Adresse hat ihre eigene Herkunft"
        );

        // Gescheitertes Laden von B: Die Herkunft bleibt A.
        let (t, _klein) = super::super::tests::zustand_mit_ring(2);
        t.geraete_folger.merke_herkunft(0, Some(("A".into(), 3)));
        let mut klang = klangstand(&projekt(), None, 48_000).unwrap();
        klang.herkunft = Some(("B".into(), 1));
        let absicht = reserviere(&t, Seqadresse::Global);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&t).unwrap();
        assert!(
            uebernehme(
                &t,
                Seqadresse::Global,
                klang,
                leere_clips(),
                absicht,
                auftrag,
                None
            )
            .is_err()
        );
        assert_eq!(
            t.geraete_folger.herkunft(0),
            Some(("A".to_string(), 3)),
            "gescheitert: die Herkunft bleibt"
        );
    }

    const RATE: u32 = 48_000;

    /// Kick auf den Vierteln, ein Bass in zwei gehaltenen Noten dazwischen, Pegel, Pan, Send A und — mit `mit_mix` —
    /// das Feld `mix`: Raum, Delay, Ducker von der Kick auf den Bass, Returntiefe, Summenkette „sauber“. Snare und
    /// HiHat bleiben ohne Noten: Im Render fehlen sie, live sind sie Stimmen — der Bass ist live Stimme 4, im Render
    /// Stimme 2. Die Spurwerte müssen darum nach Kennung gehen, nicht nach Platz.
    pub(super) fn live_render_projekt(mit_mix: bool) -> Project {
        use crate::projekt::seqmix::{SeqMix, SeqMixSpur, SeqSumme};
        use crate::projekt::{MusicalTime, NoteMode, ObjectId};
        let mut p = projekt();
        let ids = p.global_sequencer.as_ref().unwrap().track_ids.clone();
        let (kick, bass) = (ids[0].clone(), ids[3].clone());
        let muster_id = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        let vorlage = muster.notes[0].clone();
        muster.notes.clear();
        let note = |nr: u32, spur: &ObjectId, start: i64, dauer: i64, modus: NoteMode| {
            let mut n = vorlage.clone();
            n.id = ObjectId(format!("live-render-{nr}"));
            n.track_id = spur.clone();
            n.start = MusicalTime::ticks(start);
            n.duration = MusicalTime::ticks(dauer);
            n.pitch = 36;
            n.velocity = 100;
            n.mode = modus;
            n
        };
        for (nr, start) in [0, 960, 1920, 2880].into_iter().enumerate() {
            muster
                .notes
                .push(note(nr as u32, &kick, start, 240, NoteMode::OneShot));
        }
        // Der Bass setzt jeweils eine Achtel nach dem Ausklingen der Duckkurve ein und wird von der nächsten Kick
        // geduckt; die zwei Noten überlappen nicht.
        muster
            .notes
            .push(note(10, &bass, 1440, 840, NoteMode::Gate));
        muster
            .notes
            .push(note(11, &bass, 2400, 1200, NoteMode::Gate));
        for t in &mut p.tracks {
            if t.id == kick {
                t.channel.gain_db = -2.0;
                t.channel.effect_send = 0.3;
            } else if t.id == bass {
                t.channel.gain_db = -4.0;
                t.channel.pan = -0.6;
                t.channel.effect_send = 0.0;
            }
        }
        if mit_mix {
            p.global_sequencer.as_mut().unwrap().state.mix = Some(SeqMix {
                regler: std::collections::BTreeMap::from([
                    ("hall.decaySeconds".to_string(), 1.2),
                    ("delay.feedback".to_string(), 0.35),
                ]),
                duck_quelle: Some(kick.clone()),
                duck_return_db: 4.0,
                summe: SeqSumme {
                    aktiv: true,
                    preset: Some("sauber".into()),
                    fassung: None,
                },
                spuren: std::collections::BTreeMap::from([
                    (
                        bass.0.clone(),
                        SeqMixSpur {
                            raum: 0.3,
                            delay: 0.0,
                            duck_db: 8.0,
                            ..SeqMixSpur::default()
                        },
                    ),
                    (
                        kick.0.clone(),
                        SeqMixSpur {
                            raum: 0.1,
                            delay: 0.25,
                            duck_db: 0.0,
                            ..SeqMixSpur::default()
                        },
                    ),
                ]),
            });
        }
        p.validate().unwrap();
        p
    }

    /// Der Render: der Offline-Zwilling (`compile_sequencer_render` → `rendere_roh` → `bereite_stimmen`), zwei
    /// Durchläufe.
    fn render_summe(p: &Project, mit_bussen: bool) -> Vec<f32> {
        let mut plan = crate::projekt::planung::compile_sequencer_render(p, 2, RATE).unwrap();
        assert!(
            plan.busse.is_some(),
            "der Render des Sequenzers trägt seine Busse"
        );
        if !mit_bussen {
            plan.busse = None;
        }
        crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap()
    }

    /// Live: derselbe Klangstand und derselbe Klangstapel wie bei `uebernehme_und_schalte`, in einen frischen Mixer
    /// gesendet; die Ereignisse desselben Plans an die Stimmen des Besitzers (Rack-Reihenfolge, wie
    /// `routing_fuer_zeitlinie`); die Summe aus der Mischschleife des Sequenzers mal Sequenzerpegel, wie der
    /// Callback sie bildet (`Mixer::rendere_pattern_live`). Dasselbe Einschwingen (0,4 s) wie der Render.
    fn live_summe(p: &Project) -> Vec<f32> {
        live_summe_nach(Vec::new(), p, |_| true)
    }

    fn live_summe_bloecke(p: &Project, block: usize) -> Vec<f32> {
        live_summe_nach_bloecke(Vec::new(), p, |_| true, block)
    }

    /// Der Klangstapel eines Projekts, wie ihn das Klangladen sendet — samt den seriellen Effektfolgen der Stimmen,
    /// gebaut wie in [`uebernehme_und_schalte`] über ein frisches Register des Steuerpfads (jede gebaute Folge trägt
    /// die Baurevision 1). Ohne Effekte kommt kein Folgebefehl dazu.
    fn stapel(p: &Project) -> Vec<AudioBefehl> {
        let (befehle, hinweise) = stapel_roh(p);
        assert!(hinweise.is_empty(), "{hinweise:?}");
        befehle
    }

    /// Der Stapel und die Hinweise des Klangladens — für ein Projekt von der Platte, das welche haben darf.
    pub(super) fn stapel_roh(p: &Project) -> (Vec<AudioBefehl>, Vec<String>) {
        let klang = klangstand(p, None, RATE).unwrap();
        let mut befehle = klangbefehle(Seqadresse::Global, &klang, &leere_clips());
        // Klang je Muster: die Tafel hinter dem Stapel, wie `uebernehme_und_schalte` sie schickt. Ohne
        // `extensions.musterKlang` kein Befehl.
        if let Some(tafel) = super::super::klang_tafel_live(p).unwrap() {
            befehle.push(SeqBefehl::KlangTafel(Some(Box::new(tafel))).an(Seqadresse::Global));
        }
        let folgen = (0..crate::audio::MAX_STIMMEN)
            .map(|i| crate::server::effektfolgen::Folge {
                ziel: crate::audio::EffektZiel::Stimme {
                    seq_deck: None,
                    stimme: i as u8,
                },
                effekte: klang.effektfolgen.get(i).cloned().unwrap_or_default(),
            })
            .collect();
        let (fx, _) = crate::server::effektfolgen::Register::default()
            .vorbereite(folgen, klang.rate, klang.bpm)
            .unwrap();
        befehle.extend(fx);
        (befehle, klang.hinweise)
    }

    fn live_summe_nach(
        vorher: Vec<AudioBefehl>,
        p: &Project,
        nimm: impl Fn(&AudioBefehl) -> bool,
    ) -> Vec<f32> {
        live_summe_nach_bloecke(vorher, p, nimm, 480)
    }

    /// Der Live-Zwilling in Blöcken der Grösse `block`. Die Bahnen bindet er wie die Zeitlinie
    /// live.
    fn live_summe_nach_bloecke(
        vorher: Vec<AudioBefehl>,
        p: &Project,
        nimm: impl Fn(&AudioBefehl) -> bool,
        block_frames: usize,
    ) -> Vec<f32> {
        let mut mixer = crate::audio::Mixer::neu(RATE as f32);
        for befehl in vorher
            .into_iter()
            .chain(stapel(p).into_iter().filter(|b| nimm(b)))
        {
            drop(mixer.befehl(befehl));
        }
        let plan = crate::projekt::planung::compile_sequencer_render(p, 2, RATE).unwrap();
        let spuren = besitzerspuren(p, None).unwrap();
        let routen: Vec<_> = plan
            .tracks
            .iter()
            .map(|t| {
                let platz = spuren.iter().position(|s| s.id == t.id).unwrap();
                (
                    plan.registry.handle(&t.id).unwrap(),
                    Stimme::von_index(platz),
                )
            })
            .collect();
        let spurrefs: Vec<&Track> = plan.tracks.iter().collect();
        let (routing, ausgelassen) = crate::projekt::planung::binde_automation(
            &plan.registry,
            &spurrefs,
            plan.automation.iter(),
        )
        .eintragen(crate::audio::EreignisRouting::neu(&routen).unwrap());
        assert_eq!(ausgelassen, 0);
        let mut payload = CallbackPayload::with_capacity(plan.timeline.event_count().max(1));
        let mut block = vec![0.0f32; 480 * 2];
        for _ in 0..(RATE as usize * 2 / 5).div_ceil(480) {
            mixer.rendere_pattern_live(&mut block, &payload, routing);
        }
        let frames = plan.frames as usize;
        let block_frames = block_frames.clamp(1, frames.max(1));
        let mut block = vec![0.0f32; block_frames * 2];
        let mut planer = crate::projekt::planung::BlockPlanner::new(plan.timeline).unwrap();
        let mut aus = Vec::with_capacity(frames * 2);
        while aus.len() / 2 < frames {
            let von = aus.len() / 2;
            let n = block_frames.min(frames - von);
            planer
                .plan_block(von as u64, n as u32, &mut payload)
                .unwrap();
            mixer.rendere_pattern_live(&mut block[..n * 2], &payload, routing);
            aus.extend_from_slice(&block[..n * 2]);
        }
        aus
    }

    fn seite_quadrat(x: &[f32], seite: usize) -> f64 {
        let n = (x.len() / 2).max(1) as f64;
        x.iter()
            .skip(seite)
            .step_by(2)
            .map(|v| f64::from(*v) * f64::from(*v))
            .sum::<f64>()
            / n
    }

    /// Mittlerer Pegel beider Seiten in dB.
    fn pegel_db(x: &[f32]) -> f64 {
        10.0 * ((seite_quadrat(x, 0) + seite_quadrat(x, 1)) / 2.0)
            .max(1e-24)
            .log10()
    }

    /// Links minus rechts in dB.
    fn balance_db(x: &[f32]) -> f64 {
        10.0 * (seite_quadrat(x, 0).max(1e-24) / seite_quadrat(x, 1).max(1e-24)).log10()
    }

    pub(super) fn groesste_abweichung(a: &[f32], b: &[f32]) -> f32 {
        a.iter()
            .zip(b)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max)
    }

    /// Die Summen stimmen Sample für Sample bis auf Rundung überein; Pegel (Grundpegel 0,8 in beiden), Balance (der Pan
    /// gilt live) und Mix (Effektpaar, Raum, Delay, Ducker, Summenkette) einzeln.
    ///
    /// Kontrollen: Der Mix wirkt hier wirklich (ohne Feld klingt dasselbe Dokument anders); derselbe Plan ohne
    /// Busse. Jede dieser Abweichungen fände die Prüfung also.
    #[test]
    fn dasselbe_dokument_klingt_live_wie_im_render() {
        let p = live_render_projekt(true);
        let live = live_summe(&p);
        let render_ganz = render_summe(&p, true);
        let n = live.len();
        assert!(
            n >= 2 * 2 * RATE as usize && render_ganz.len() >= n,
            "zwei Takte bei 120 BPM: live {n}, Render {}",
            render_ganz.len()
        );
        let render = &render_ganz[..n];
        let spitze = live.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        let abstand = groesste_abweichung(&live, render);
        assert!(
            abstand <= 2e-4 * spitze,
            "live gegen Render: grösste Abweichung {abstand} bei Spitze {spitze}"
        );
        let (pegel_live, pegel_render) = (pegel_db(&live), pegel_db(render));
        assert!(
            (pegel_live - pegel_render).abs() < 0.01,
            "Pegel live {pegel_live:.3} dB, Render {pegel_render:.3} dB"
        );
        let (balance_live, balance_render) = (balance_db(&live), balance_db(render));
        assert!(
            (balance_live - balance_render).abs() < 0.05,
            "Balance live {balance_live:.3} dB, Render {balance_render:.3} dB"
        );
        assert!(
            balance_live > 0.5,
            "der Bass steht links (Pan −0,6): Balance {balance_live:.3} dB"
        );
        // Der Mix wirkt wirklich, live wie im Render: ohne Feld klingt dasselbe Dokument anders.
        let ohne_mix = live_summe(&live_render_projekt(false));
        let wirkung = groesste_abweichung(&live, &ohne_mix);
        assert!(
            wirkung > 0.05 * spitze,
            "der Mix muss wirken: grösste Abweichung {wirkung}"
        );
        let gestern = render_summe(&p, false);
        let gestern = &gestern[..n.min(gestern.len())];
        assert!(
            (pegel_db(gestern) - pegel_live).abs() > 1.0,
            "Kontrolle: ohne Busse Pegel {:.3} dB gegen live {pegel_live:.3} dB",
            pegel_db(gestern)
        );
        assert!(
            groesste_abweichung(&live, gestern) > 0.05 * spitze,
            "Kontrolle: ohne Busse muss der Vergleich abweichen"
        );
        let mut mittig = p.clone();
        for t in &mut mittig.tracks {
            t.channel.pan = 0.0;
        }
        let balance_mittig = balance_db(&live_summe(&mittig));
        assert!(
            (balance_mittig - balance_render).abs() > 0.5,
            "Kontrolle: ohne Pan Balance {balance_mittig:.3} dB gegen Render {balance_render:.3} dB"
        );
    }

    /// Ein Stereo-Sample klingt im Studio wie in der Datei: dasselbe Dokument, auf der Bassspur eine Aufnahme mit
    /// zwei verschiedenen Seiten.
    #[test]
    fn ein_stereo_sample_klingt_live_wie_im_render() {
        let p = live_render_projekt(true);
        let bass = p.global_sequencer.as_ref().unwrap().track_ids[3].clone();
        let platz = besitzerspuren(&p, None)
            .unwrap()
            .iter()
            .position(|s| s.id == bass)
            .unwrap();
        let frames = 2 * RATE as usize;
        let aufnahme = |mitte: bool| {
            let pcm: Vec<f32> = (0..frames)
                .flat_map(|n| {
                    let t = n as f32 / RATE as f32 * std::f32::consts::TAU;
                    let (l, r) = (0.4 * (180.0 * t).sin(), 0.4 * (270.0 * t).sin());
                    if mitte { [(l + r) * 0.5; 2] } else { [l, r] }
                })
                .collect();
            Arc::new(crate::decode::TrackPuffer::fuer_test(
                pcm.into_boxed_slice(),
                2,
                RATE,
                frames,
            ))
        };
        let live = |puffer: &crate::decode::GeteilterTrack| {
            live_summe_dann(
                &p,
                vec![
                    SeqBefehl::Clip(Stimme::von_index(platz), Some(Arc::clone(puffer)))
                        .an(Seqadresse::Global),
                ],
            )
        };
        let stereo = aufnahme(false);
        let mut plan = crate::projekt::planung::compile_sequencer_render(&p, 2, RATE).unwrap();
        for t in &mut plan.tracks {
            if t.id == bass
                && let TrackContent::Instrument { instrument } = &mut t.content
            {
                instrument.sample_source_id = Some(crate::projekt::ObjectId("probe".into()));
                instrument.root_note = 36;
            }
        }
        let datei = crate::audio::mustervorhoeren::rendere_roh(
            plan,
            &[(bass.clone(), Arc::clone(&stereo))],
            &mut || false,
        )
        .unwrap();
        let studio = live(&stereo);
        let n = studio.len();
        assert!(datei.len() >= n);
        let spitze = studio.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        let abstand = groesste_abweichung(&studio, &datei[..n]);
        assert!(
            abstand <= 2e-4 * spitze,
            "live gegen Datei: grösste Abweichung {abstand} bei Spitze {spitze}"
        );
        let frueher = groesste_abweichung(&live(&aufnahme(true)), &datei[..n]);
        assert!(
            frueher > 0.05 * spitze,
            "Kontrolle: die andere Mitte weicht nur um {frueher} ab"
        );
    }

    #[test]
    fn fassung_zwei_der_summe_klingt_live_wie_im_render() {
        let mut p = live_render_projekt(true);
        p.global_sequencer
            .as_mut()
            .unwrap()
            .state
            .mix
            .as_mut()
            .unwrap()
            .summe
            .fassung = Some(2);
        p.validate().unwrap();
        let render_ganz = render_summe(&p, true);
        for block in [128, 480, 1024] {
            let live = live_summe_bloecke(&p, block);
            let n = live.len();
            assert!(render_ganz.len() >= n, "Render kürzer als live");
            let spitze = live.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
            let abstand = groesste_abweichung(&live, &render_ganz[..n]);
            assert!(
                abstand <= 2e-4 * spitze,
                "Block {block}: live gegen Render grösste Abweichung {abstand} bei Spitze {spitze}"
            );
        }
        // Kontrolle mit Schub bis in den Begrenzer: Mit den 7 dB von „sauber“ arbeitet die Kette für diese Vorlage
        // linear (Spitze 0,29), und 0,8 · K(x) ist K(0,8 · x) bis auf Rundung; die Fassung wäre unsichtbar. Mit 18 dB
        // greift der Begrenzer: Fassung 2 hält die Decke, Fassung 1 liegt um den Grundpegel (1,94 dB) darunter — das
        // Feld kommt also im Render an.
        let mit_schub = |fassung: Option<u8>| {
            let mut q = live_render_projekt(true);
            let mix = q
                .global_sequencer
                .as_mut()
                .unwrap()
                .state
                .mix
                .as_mut()
                .unwrap();
            mix.regler.insert("limit.boostDb".to_string(), 18.0);
            mix.summe.fassung = fassung;
            q.validate().unwrap();
            render_summe(&q, true)
        };
        let (zwei, eins) = (mit_schub(Some(2)), mit_schub(None));
        let spitze_zwei = zwei.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let spitze_eins = eins.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            spitze_zwei > 1.1 * spitze_eins,
            "Kontrolle: Fassung 2 hält die Decke, Fassung 1 darunter (Spitzen {spitze_zwei}/{spitze_eins})"
        );
    }

    /// Das Projekt von [`live_render_projekt`] (ohne Mix) mit einem Charon dahinter, der vier Achtel je Durchlauf
    /// spielt. `fahrt`: eine Musterbahn auf seinen Filter, 300 → 3000 Hz exponentiell über den Takt.
    fn fahrt_projekt(fahrt: bool) -> Project {
        use crate::projekt::{
            AutomationLane, AutomationMode, AutomationPoint, MusicalTime, NoteMode, ObjectId,
        };
        let mut p = live_render_projekt(false);
        crate::projekt::geraete::tat(
            &mut p,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            0x0000_1951,
        )
        .expect("Charon angelegt");
        let charon = p.tracks.last().unwrap().id.clone();
        let muster_id = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        let vorlage = muster.notes[0].clone();
        for (nr, start) in [0i64, 960, 1920, 2880].into_iter().enumerate() {
            let mut n = vorlage.clone();
            n.id = ObjectId(format!("fahrt-note-{nr}"));
            n.track_id = charon.clone();
            n.start = MusicalTime::ticks(start + 240);
            n.duration = MusicalTime::ticks(480);
            n.pitch = 36;
            n.velocity = 100;
            n.ratchet = 1;
            n.mode = NoteMode::Gate;
            muster.notes.push(n);
        }
        if fahrt {
            let laenge = muster.length;
            let id = ObjectId("fahrt:charon:filter.baseHz".into());
            muster.automation_ids.push(id.clone());
            p.automation.push(AutomationLane {
                id,
                target_id: charon,
                effect_id: None,
                parameter: "filter.baseHz".into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: vec![
                    AutomationPoint {
                        id: ObjectId("fahrt:charon:p0".into()),
                        at: MusicalTime::ZERO,
                        value: 300.0,
                        curve: "exponentiell".into(),
                    },
                    AutomationPoint {
                        id: ObjectId("fahrt:charon:p1".into()),
                        at: laenge,
                        value: 3000.0,
                        curve: "linear".into(),
                    },
                ],
                rhythmus: None,
            });
        }
        p.validate().unwrap();
        p
    }

    /// Eine Reglerfahrt klingt live wie im Render: Dasselbe Dokument mit einer Bahn auf den Filter des
    /// Charon, einmal durch den Live-Zwilling (Bindung wie `routing_fuer_zeitlinie`, Mischschleife des
    /// Sequenzers), einmal durch `bereite_stimmen`. Beide Wege fahren dieselbe Fahrtenbank; die Fahrt fügt dem
    /// Abstand live gegen Render nichts hinzu.
    ///
    /// Kontrolle: Die Fahrt wirkt (mit und ohne Bahn klingt es live wie im Render deutlich verschieden).
    #[test]
    fn reglerfahrt_klingt_live_wie_im_render() {
        let (mit, ohne) = (fahrt_projekt(true), fahrt_projekt(false));
        let (live_mit, live_ohne) = (live_summe(&mit), live_summe(&ohne));
        let (render_mit, render_ohne) = (render_summe(&mit, true), render_summe(&ohne, true));
        let n = live_mit.len().min(render_mit.len()).min(render_ohne.len());
        let spitze = live_mit[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        let wirkung_live = groesste_abweichung(&live_mit[..n], &live_ohne[..n]);
        let wirkung_render = groesste_abweichung(&render_mit[..n], &render_ohne[..n]);
        assert!(
            wirkung_live > 0.01 * spitze && wirkung_render > 0.01 * spitze,
            "die Fahrt muss wirken: live {wirkung_live}, Render {wirkung_render}, Spitze {spitze}"
        );
        let abstand_mit = groesste_abweichung(&live_mit[..n], &render_mit[..n]);
        let abstand_ohne = groesste_abweichung(&live_ohne[..n], &render_ohne[..n]);
        assert!(
            abstand_mit <= abstand_ohne + 2e-4 * spitze,
            "live gegen Render mit Fahrt {abstand_mit}, ohne Fahrt {abstand_ohne}, Spitze {spitze}"
        );
    }

    /// Blockweise gleich am Stück: Derselbe Live-Lauf mit Reglerfahrt in Blöcken zu 128, 480 und 1024 Frames und
    /// am Stück. Die Bank zählt ihren Kontrolltakt ab dem Ereignisframe, nicht je Block.
    #[test]
    fn reglerfahrt_blockweise_gleich_am_stueck() {
        let p = fahrt_projekt(true);
        let am_stueck = live_summe_bloecke(&p, usize::MAX);
        let spitze = am_stueck.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        for block in [128, 480, 1024] {
            let b = live_summe_bloecke(&p, block);
            assert_eq!(b.len(), am_stueck.len());
            let abstand = groesste_abweichung(&b, &am_stueck);
            // −120 dBFS: Bits dürfen sich nur über die Denormal-Säuberung je Block bewegen.
            assert!(
                abstand <= 2e-6,
                "Block {block}: grösste Abweichung {abstand}"
            );
        }
    }

    /// Ein voriger Mix bleibt nicht stehen: Der Live-Sequenzer lebt über ein Klangladen hinaus. Nach einem
    /// Projekt mit Mix klingt eines ohne Feld wie in einem frischen Sequenzer — die Busse setzen jeden Wert
    /// ausdrücklich, auch eine Null, nach der Grundstellung.
    #[test]
    fn ein_voriger_mix_bleibt_nicht_stehen() {
        let mit = live_render_projekt(true);
        let ohne = live_render_projekt(false);
        let frisch = live_summe(&ohne);
        let spitze = frisch.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        let nachher = live_summe_nach(stapel(&mit), &ohne, |_| true);
        let abstand = groesste_abweichung(&frisch, &nachher);
        assert!(
            abstand <= 1e-4 * spitze,
            "nach einem Projekt mit Mix: grösste Abweichung {abstand} bei Spitze {spitze}"
        );
        let stehen = live_summe_nach(stapel(&mit), &ohne, |b| {
            !matches!(
                b,
                AudioBefehl::Seq(_, SeqBefehl::Mix(_) | SeqBefehl::MixMaske { .. })
            )
        });
        assert!(
            groesste_abweichung(&frisch, &stehen) > 0.05 * spitze,
            "Kontrolle: ohne Mixbefehle müsste der vorige Mix stehen bleiben"
        );
    }

    /// Nach einem Stück mit offenen Trommeln klingt sie links und rechts gleich, auch wenn dort eben noch eine offene Hat
    /// neben der Mitte saß. Kontrolle: Ohne das kleine Stück dazwischen steht der Platz offen.
    #[test]
    fn eine_neue_spur_erbt_das_stereobild_des_vorigen_stuecks_nicht() {
        let (mut gross, _) = projekt_mit_kerberos();
        let seq = gross.global_sequencer.as_ref().unwrap();
        let mix = seq.state.mix.clone().expect("neue Trommeln stehen offen");
        let offen = |id: &crate::projekt::ObjectId| {
            let zug = mix.spuren.get(&id.0);
            zug.is_some_and(|z| z.weite > 0.0)
        };
        let platz = seq.track_ids.iter().position(offen).unwrap();
        let hat = seq.track_ids[platz].clone();
        let spur = gross.tracks.iter_mut().find(|t| t.id == hat).unwrap();
        spur.channel.pan = 0.4;
        let klein = projekt();
        assert!(platz >= klein.global_sequencer.as_ref().unwrap().track_ids.len());
        // Wie laut die neue Spur links ist, und wie weit ihre Seiten auseinandergehen.
        let neue_spur = |davor: Vec<AudioBefehl>| {
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            let stimme = Stimme::von_index(platz);
            for b in davor {
                drop(mixer.befehl(b));
            }
            for b in [
                SeqBefehl::StimmenZahl(platz as u8 + 1),
                SeqBefehl::Klang(stimme, Klangart::HiHat),
                SeqBefehl::Schritt(stimme, 0, true),
            ] {
                drop(mixer.befehl(b.an(Seqadresse::Global)));
            }
            let mut block = [0.0f32; 480 * 2];
            // Bis jemand spielt, sind die Rampen angekommen.
            for _ in 0..50 {
                mixer.rendere(&mut block, 2);
            }
            drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
            let (mut laut, mut auseinander) = (0.0f32, 0.0f32);
            for _ in 0..20 {
                mixer.rendere(&mut block, 2);
                for [links, rechts] in block.as_chunks::<2>().0 {
                    laut = laut.max(links.abs());
                    auseinander = auseinander.max((links - rechts).abs());
                }
            }
            (laut, auseinander)
        };
        let beide = stapel(&gross).into_iter().chain(stapel(&klein)).collect();
        let (laut, auseinander) = neue_spur(beide);
        assert!(laut > 1e-3, "Kontrolle gegen Stille: {laut}");
        assert_eq!(auseinander, 0.0, "die neue Spur steht in der Mitte");
        let (_, auseinander) = neue_spur(stapel(&gross));
        assert!(
            auseinander > 0.02 * laut,
            "Kontrolle: auf diesem Platz saß eine offene Hat ({auseinander}, laut {laut})"
        );
    }

    /// [`live_render_projekt`] mit Glanz (Schimmer, eigenes Ducking) und einem Zug je Spur: der Bass leiser und in den Glanz,
    /// und Raum und Glanz weichen ihm, die Kick mit Zugpegel. `aendere` stellt danach Stumm, Solo oder Freeze.
    fn mixer_projekt(
        aendere: impl Fn(&mut Project, &crate::projekt::ObjectId, &crate::projekt::ObjectId),
    ) -> Project {
        let mut p = live_render_projekt(true);
        let ids = p.global_sequencer.as_ref().unwrap().track_ids.clone();
        let (kick, bass) = (ids[0].clone(), ids[3].clone());
        let mix = p
            .global_sequencer
            .as_mut()
            .unwrap()
            .state
            .mix
            .as_mut()
            .unwrap();
        for (kennung, wert) in [
            ("melinoe.shimmer", 0.6),
            ("melinoe.intervalSemitones", 7.0),
            ("melinoe.duckDb", 6.0),
            ("melinoe.decaySeconds", 6.0),
            ("weich.raumDb", 9.0),
            ("weich.glanzDb", 12.0),
        ] {
            mix.regler.insert(kennung.into(), wert);
        }
        let zug = mix.spuren.get_mut(&bass.0).unwrap();
        (zug.glanz, zug.pegel_db, zug.breite, zug.fuehrt) = (0.6, -5.0, 1.5, true);
        mix.spuren.get_mut(&kick.0).unwrap().pegel_db = -2.0;
        aendere(&mut p, &kick, &bass);
        p.validate().unwrap();
        p
    }

    fn vergleiche_live_und_render(p: &Project, was: &str) -> (Vec<f32>, f32) {
        let live = live_summe(p);
        let render = render_summe(p, true);
        let render = &render[..live.len().min(render.len())];
        let spitze = live.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let abstand = groesste_abweichung(&live, render);
        assert!(
            abstand <= 2e-4 * spitze.max(1e-3),
            "{was}: live gegen Render grösste Abweichung {abstand} bei Spitze {spitze}"
        );
        (live, spitze)
    }

    /// Glanz, Zugpegel, Breite, Stumm und Solo klingen live wie im Render — auch die stumme Kick, die weiter
    /// pumpt, und die Solospur. Kontrollen: Jeder dieser Eingriffe ändert den Klang gegen das Dokument davor, und
    /// eine stumme Kick klingt anders als eine, die es im Muster nicht gibt (der Bass pumpt noch).
    #[test]
    fn glanz_zug_stumm_und_solo_klingen_live_wie_im_render() {
        let gestern = live_summe(&live_render_projekt(true));
        let (offen, spitze) =
            vergleiche_live_und_render(&mixer_projekt(|_, _, _| {}), "Glanz und Zug");
        assert!(spitze > 0.02, "Kontrolle gegen Stille: {spitze}");
        assert!(
            groesste_abweichung(&offen, &gestern) > 0.05 * spitze,
            "Kontrolle: Glanz und Zug müssen wirken"
        );
        let stelle = |p: &mut Project, id: &crate::projekt::ObjectId, stumm: bool, solo: bool| {
            let t = p.tracks.iter_mut().find(|t| &t.id == id).unwrap();
            (t.channel.mute, t.channel.solo) = (stumm, solo);
        };
        let (stumm, _) = vergleiche_live_und_render(
            &mixer_projekt(|p, kick, _| stelle(p, kick, true, false)),
            "stumme Kick",
        );
        let (solo, spitze_solo) = vergleiche_live_und_render(
            &mixer_projekt(|p, _, bass| stelle(p, bass, false, true)),
            "Bass allein",
        );
        assert!(groesste_abweichung(&offen, &stumm) > 0.05 * spitze);
        assert!(
            groesste_abweichung(&stumm, &solo) <= 1e-5 * spitze_solo.max(1e-3),
            "Kick stumm und Bass allein sind hier dasselbe Bild: Die stumme Kick pumpt in beiden"
        );
        let ohne_kick = live_summe(&mixer_projekt(|p, kick, _| {
            for m in &mut p.patterns {
                m.notes.retain(|n| &n.track_id != kick);
            }
        }));
        assert!(
            groesste_abweichung(&stumm, &ohne_kick) > 0.02 * spitze_solo,
            "Kontrolle: ohne Anschläge der Kick pumpt der Bass nicht"
        );
    }

    /// Der Clubfilter über alles außer der Kick klingt live wie im Render: Beide gehen denselben Mischweg.
    /// Kontrollen: Er wirkt in beide Richtungen, und mit der Kick hindurch ist es ein anderer Klang.
    #[test]
    fn der_clubfilter_klingt_live_wie_im_render() {
        let stand = |position: f64, kick_hindurch: bool| {
            mixer_projekt(|p, kick, _| {
                let mix = p
                    .global_sequencer
                    .as_mut()
                    .unwrap()
                    .state
                    .mix
                    .as_mut()
                    .unwrap();
                mix.regler.insert("clubfilter.position".into(), position);
                if kick_hindurch {
                    mix.spuren.get_mut(&kick.0).unwrap().vorbei = Some(false);
                }
            })
        };
        let (offen, spitze) = vergleiche_live_und_render(&stand(0.0, false), "Mitte");
        let (dumpf, _) = vergleiche_live_und_render(&stand(-0.45, false), "Tiefpass");
        let (duenn, _) = vergleiche_live_und_render(&stand(0.5, false), "Hochpass");
        let (alles, _) = vergleiche_live_und_render(&stand(-0.45, true), "auch die Kick");
        for (a, b) in [(&offen, &dumpf), (&offen, &duenn), (&dumpf, &alles)] {
            assert!(groesste_abweichung(a, b) > 0.02 * spitze, "Kontrolle");
        }
    }

    /// Freeze ist ein Regler wie jeder andere: Er kommt aus dem Dokument an, live wie im Render, und hält.
    #[test]
    fn freeze_kommt_aus_dem_dokument() {
        let frost = |wert: f64| {
            mixer_projekt(|p, _, _| {
                p.global_sequencer
                    .as_mut()
                    .unwrap()
                    .state
                    .mix
                    .as_mut()
                    .unwrap()
                    .regler
                    .insert("melinoe.freeze".into(), wert);
            })
        };
        let (gefroren, _) = vergleiche_live_und_render(&frost(1.0), "Freeze");
        let (offen, _) = vergleiche_live_und_render(&frost(0.0), "ohne Freeze");
        assert!(groesste_abweichung(&gefroren, &offen) > 1e-3);
    }

    /// Das Projekt von [`fahrt_projekt`] (ohne Bahn), nur der Charon klingt (Kick und Bass schweigen, damit das
    /// Hochband seins ist), dazu eine Kopie des Musters und die Kette aus beiden. `eigen`: Muster 1 hat Filter
    /// 300 Hz, Muster 2 Filter 2000 Hz als eigenen Klang.
    fn klang_projekt(eigen: bool) -> Project {
        use crate::projekt::PatternRepeat;
        let mut p = fahrt_projekt(false);
        let charon = p.tracks.last().unwrap().id.clone();
        let geraet = crate::projekt::geraete::lesen(&p).unwrap().unwrap().liste[0]
            .id
            .clone();
        let m1 = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        for m in &mut p.patterns {
            m.notes.retain(|n| n.track_id == charon);
        }
        let m2 = crate::projekt::bearbeitung::muster_kopieren(&mut p, &m1).unwrap();
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.chain = vec![
            PatternRepeat::new(m1.clone(), 1),
            PatternRepeat::new(m2.clone(), 1),
        ];
        state.chain_enabled = true;
        if eigen {
            for (m, hz) in [(&m1, 300.0), (&m2, 2000.0)] {
                crate::projekt::geraete::tat(
                    &mut p,
                    &serde_json::json!({"tat":"geraetWerte","geraet":geraet,"muster":m,"werte":{"bass":{"filter.baseHz":hz}}}),
                    0,
                )
                .expect("Wert im Muster");
            }
        }
        p.validate().unwrap();
        p
    }

    /// [`klang_projekt`] mit einer Pegelbahn im ersten der zwei Muster, Punkte als (Tick, Faktor).
    fn pegelbahn_projekt(punkte: &[(i64, f64)]) -> Project {
        let mut p = klang_projekt(false);
        let charon = p.tracks.last().unwrap().id.clone();
        bahn_ins_muster(&mut p, charon, "linearGain", punkte);
        p.validate().unwrap();
        p
    }

    /// Legt eine Bahn in das erste Muster der Folge.
    fn bahn_ins_muster(
        p: &mut Project,
        ziel: crate::projekt::ObjectId,
        regler: &str,
        punkte: &[(i64, f64)],
    ) {
        use crate::projekt::{
            AutomationLane, AutomationMode, AutomationPoint, MusicalTime, ObjectId,
        };
        let state = &p.global_sequencer.as_ref().unwrap().state;
        let muster = state
            .chain
            .first()
            .map_or(&state.playing_pattern_id, |glied| &glied.pattern_id)
            .clone();
        let id = ObjectId(format!("bahn:{regler}"));
        p.patterns
            .iter_mut()
            .find(|m| m.id == muster)
            .unwrap()
            .automation_ids
            .push(id.clone());
        p.automation.push(AutomationLane {
            target_id: ziel,
            effect_id: None,
            parameter: regler.into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: punkte
                .iter()
                .enumerate()
                .map(|(i, &(tick, value))| AutomationPoint {
                    id: ObjectId(format!("{}:{i}", id.0)),
                    at: MusicalTime::ticks(tick),
                    value,
                    curve: "linear".into(),
                })
                .collect(),
            rhythmus: None,
            id,
        });
    }

    /// Die Kette läuft zweimal: Im ersten Muster steht der Charon auf still, im zweiten klingt er wie ohne Bahn. Eine
    /// Ausblendung ist in der Datei so glatt wie live: Punkte alle 60 Ticks, wie die Oberfläche sie malt.
    /// Kontrolle: Unter der Bahn ist es wirklich leiser.
    #[test]
    fn eine_pegelfahrt_gilt_nur_in_ihrem_muster_live_wie_in_der_datei() {
        let (ohne, spitze) = vergleiche_live_und_render(&klang_projekt(false), "ohne Bahn");
        assert!(spitze > 0.02, "Kontrolle gegen Stille: {spitze}");
        let (stumm, _) = vergleiche_live_und_render(&pegelbahn_projekt(&[(0, 0.0)]), "still");
        let muster = ohne.len() / 4;
        let teil = |x: &[f32], nr: usize| -> Vec<f32> {
            // Der Anfang bleibt außen vor: Dort klingt der Rest des Musters davor aus.
            x[nr * muster + muster / 8..(nr + 1) * muster - 64].to_vec()
        };
        for runde in [0, 2] {
            let laut = teil(&stumm, runde)
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(laut < 1e-3 * spitze, "Runde {runde}: unter der Bahn {laut}");
            let abstand = groesste_abweichung(&teil(&stumm, runde + 1), &teil(&ohne, runde + 1));
            assert!(
                abstand < 1e-3 * spitze,
                "Runde {runde}: im zweiten Muster weicht der Charon um {abstand} ab"
            );
        }
        let treppe: Vec<(i64, f64)> = (0..64).map(|i| (i * 60, 1.0 - i as f64 / 64.0)).collect();
        let (blende, _) = vergleiche_live_und_render(&pegelbahn_projekt(&treppe), "Ausblendung");
        assert!(
            groesste_abweichung(&blende, &ohne) > 0.1 * spitze,
            "Kontrolle"
        );
    }

    #[test]
    fn die_clubfilterfahrt_klingt_live_wie_in_der_datei() {
        let stand = |fahrt: bool| {
            mixer_projekt(|p, _, _| {
                let sequenzer = p.global_sequencer.as_ref().unwrap().id.clone();
                if fahrt {
                    bahn_ins_muster(
                        p,
                        sequenzer,
                        "clubfilter.position",
                        &[(0, -0.7), (3840, 0.0)],
                    );
                }
            })
        };
        let (offen, spitze) = vergleiche_live_und_render(&stand(false), "ohne Fahrt");
        let (gefahren, _) = vergleiche_live_und_render(&stand(true), "mit Fahrt");
        assert!(groesste_abweichung(&offen, &gefahren) > 0.02 * spitze);
    }

    /// Über zwei Durchgänge gezogen klingt sie anders als zweimal dieselbe. Kontrolle: Sie wirkt überhaupt.
    #[test]
    fn die_fahrt_im_stueck_klingt_wie_im_muster_und_live_wie_in_der_datei() {
        use crate::projekt::{ChainSweep, ChainSweepPoint, MusicalTime, PatternRepeat};
        let punkte = [(0, -0.7), (3840, 0.0)];
        let stand = |mal: u32, im_muster: bool, im_stueck: &[(i64, f64)]| {
            mixer_projekt(|p, _, _| {
                let global = p.global_sequencer.as_mut().unwrap();
                let sequenzer = global.id.clone();
                let mut glied = PatternRepeat::new(global.state.playing_pattern_id.clone(), mal);
                if !im_stueck.is_empty() {
                    glied.sweeps = vec![ChainSweep {
                        parameter: "clubfilter.position".into(),
                        points: im_stueck
                            .iter()
                            .map(|&(tick, value)| ChainSweepPoint {
                                at: MusicalTime::ticks(tick),
                                value,
                                curve: "linear".into(),
                            })
                            .collect(),
                    }];
                }
                (global.state.chain, global.state.chain_enabled) = (vec![glied], true);
                if im_muster {
                    bahn_ins_muster(p, sequenzer, "clubfilter.position", &punkte);
                }
            })
        };
        let (offen, spitze) = vergleiche_live_und_render(&stand(1, false, &[]), "ohne Fahrt");
        let (muster, _) = vergleiche_live_und_render(&stand(1, true, &[]), "im Muster");
        let (stueck, _) = vergleiche_live_und_render(&stand(1, false, &punkte), "im Stück");
        assert!(groesste_abweichung(&offen, &stueck) > 0.02 * spitze);
        assert_eq!(groesste_abweichung(&muster, &stueck), 0.0);
        // Die Linie verdrängt die Bahn des Musters, statt sich mit ihr zu streiten.
        let beide = live_summe(&stand(1, true, &punkte));
        assert_eq!(groesste_abweichung(&beide, &stueck), 0.0);
        let lang = [(0, -0.7), (2 * 3840, 0.0)];
        let (gezogen, _) = vergleiche_live_und_render(&stand(2, false, &lang), "über zwei");
        let zweimal = live_summe(&stand(2, true, &[]));
        assert!(groesste_abweichung(&gezogen, &zweimal) > 0.02 * spitze);
    }

    /// Energie der ersten Differenz (ein grobes Hochband) der linken Seite in den Frames `[von, bis)`.
    fn hochband(x: &[f32], von: usize, bis: usize) -> f64 {
        let bis = bis.min(x.len() / 2);
        (von.max(1)..bis)
            .map(|f| {
                let d = f64::from(x[2 * f]) - f64::from(x[2 * f - 2]);
                d * d
            })
            .sum()
    }

    /// Klang je Muster wechselt an der Musterkante und klingt live wie im Render: In der Kette aus zwei Mustern
    /// trägt das zweite den Filter 2000 Hz, das erste 300 Hz — das Hochband des zweiten Fensters ist ein Vielfaches
    /// des ersten, im dritten (wieder Muster 1) ist es zurück. Live (Tafel über den Stapel, Ereignisse an die
    /// Stimmen des Besitzers) und Render (Tafel nach den Spuren des Plans) liegen so nah beieinander wie ohne
    /// eigenen Klang.
    ///
    /// Kontrolle: Ohne eigenen Klang sind beide Fenster im Hochband gleich.
    #[test]
    fn klang_je_muster_wechselt_an_der_kante_und_klingt_live_wie_im_render() {
        let (mit, ohne) = (klang_projekt(true), klang_projekt(false));
        let w = (crate::projekt::planung::compile_sequencer_render(&mit, 2, RATE)
            .unwrap()
            .frames
            / 4) as usize;
        let (render_mit, render_ohne) = (render_summe(&mit, true), render_summe(&ohne, true));
        let spitze = render_mit.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        // Gegen Stille (die stumme Fassung läge unter 1e-4): Das Charon-Hochband-Projekt hat 0,0475 Spitze.
        assert!(spitze > 0.01, "Kontrolle gegen Stille: Spitze {spitze}");
        let verhaeltnis =
            |x: &[f32], k: usize| hochband(x, k * w, (k + 1) * w) / hochband(x, 0, w).max(1e-12);
        let (v_mit, v_ohne) = (
            verhaeltnis(&render_mit[..], 1),
            verhaeltnis(&render_ohne[..], 1),
        );
        assert!(
            v_mit > 2.0,
            "das zweite Muster klingt heller: Verhaeltnis {v_mit}"
        );
        assert!(
            (v_ohne - 1.0).abs() < 0.15,
            "Kontrolle: ohne eigenen Klang gleich hell, Verhaeltnis {v_ohne}"
        );
        let v3 = verhaeltnis(&render_mit[..], 2);
        assert!(
            (v3 - 1.0).abs() < 0.2,
            "im dritten Fenster wieder Muster 1: {v3}"
        );

        let (live_mit, live_ohne) = (live_summe(&mit), live_summe(&ohne));
        let n = live_mit
            .len()
            .min(render_mit.len())
            .min(render_ohne.len())
            .min(live_ohne.len());
        assert!(n >= 4 * w, "vier Fenster live: {n} gegen {}", 4 * w);
        let v_live = verhaeltnis(&live_mit[..], 1);
        assert!(
            v_live > 2.0,
            "live klingt das zweite Muster heller: {v_live}"
        );
        let abstand_mit = groesste_abweichung(&live_mit[..n], &render_mit[..n]);
        let abstand_ohne = groesste_abweichung(&live_ohne[..n], &render_ohne[..n]);
        assert!(
            abstand_mit <= abstand_ohne + 2e-4 * spitze,
            "live gegen Render mit Klang je Muster {abstand_mit}, ohne {abstand_ohne}, Spitze {spitze}"
        );
    }

    /// Blockweise gleich am Stück: Derselbe Live-Lauf mit Klang je Muster in Blöcken zu 128, 480 und 1024
    /// Frames und am Stück — das Klang-Ereignis liegt framegenau, gleich wie geschnitten wird.
    #[test]
    fn klang_je_muster_blockweise_gleich_am_stueck() {
        let p = klang_projekt(true);
        let am_stueck = live_summe_bloecke(&p, usize::MAX);
        let spitze = am_stueck.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        // Gegen Stille (die stumme Fassung läge unter 1e-4): Das Charon-Hochband-Projekt hat 0,0475 Spitze.
        assert!(spitze > 0.01, "Kontrolle gegen Stille: Spitze {spitze}");
        for block in [128, 480, 1024] {
            let b = live_summe_bloecke(&p, block);
            assert_eq!(b.len(), am_stueck.len());
            let abstand = groesste_abweichung(&b, &am_stueck);
            assert!(
                abstand <= 2e-6,
                "Block {block}: grösste Abweichung {abstand}"
            );
        }
    }

    /// Ein Satz gleich dem Grundklang ist bitgleich: Eigener Klang an (eine Kopie des Grundklangs) ändert weder
    /// Render noch Live um ein Bit — Tafel, Klang-Ereignisse und Pegel je Platz schreiben dieselben Zahlen.
    /// Kontrolle: Ein anderer Wert im Satz ändert den Render.
    #[test]
    fn ein_satz_gleich_dem_grundklang_ist_bitgleich() {
        let grund = klang_projekt(false);
        let m1 = grund.global_sequencer.as_ref().unwrap().state.chain[0]
            .pattern_id
            .clone();
        let mut an = grund.clone();
        crate::projekt::geraete::tat(
            &mut an,
            &serde_json::json!({"tat":"musterKlang","muster":m1,"an":true}),
            0,
        )
        .expect("eigener Klang an");
        assert!(crate::projekt::geraete::musterklang::aktiv(&an));
        let bits = |x: Vec<f32>| x.into_iter().map(f32::to_bits).collect::<Vec<_>>();
        let r_grund = render_summe(&grund, true);
        assert_eq!(
            bits(r_grund.clone()),
            bits(render_summe(&an, true)),
            "Render bitgleich"
        );
        assert_eq!(
            bits(live_summe(&grund)),
            bits(live_summe(&an)),
            "live bitgleich"
        );
        let geraet = crate::projekt::geraete::lesen(&an).unwrap().unwrap().liste[0]
            .id
            .clone();
        let mut anders = an.clone();
        crate::projekt::geraete::tat(
            &mut anders,
            &serde_json::json!({"tat":"geraetWerte","geraet":geraet,"muster":m1,"werte":{"bass":{"filter.baseHz":3000}}}),
            0,
        )
        .unwrap();
        assert_ne!(
            bits(r_grund),
            bits(render_summe(&anders, true)),
            "Kontrolle: ein anderer Wert wirkt"
        );
    }

    /// [`klang_projekt`] ohne eigenen Filter, dazu je Muster ein Spurpegel des Charon: Muster 1 bei 0 dB, Muster 2
    /// bei `db2`. Die letzte Note jedes Musters klingt über die Musterkante (3120 + 960 Ticks), damit an der Kante
    /// ein Ton steht, der den Pegelwechsel trägt.
    fn klang_pegel_projekt(db2: f64) -> Project {
        let mut p = klang_projekt(false);
        let charon = p.tracks.last().unwrap().id.clone();
        for m in &mut p.patterns {
            for n in m.notes.iter_mut().filter(|n| n.track_id == charon) {
                if n.start.tick == 3120 {
                    n.duration = crate::projekt::MusicalTime::ticks(960);
                }
            }
        }
        let geraet = crate::projekt::geraete::lesen(&p).unwrap().unwrap().liste[0]
            .id
            .clone();
        let kette = p.global_sequencer.as_ref().unwrap().state.chain.clone();
        for (glied, db) in kette.iter().zip([0.0, db2]) {
            crate::projekt::geraete::tat(
                &mut p,
                &serde_json::json!({"tat":"geraetWerte","geraet":geraet,"muster":glied.pattern_id,"pegelDb":{"bass":db}}),
                0,
            )
            .expect("Pegel im Muster");
        }
        p.validate().unwrap();
        p
    }

    /// Die erste Stelle in `[von, bis)`, an der die erste Differenz der linken Seite von `x` die von `ohne` um mehr
    /// als `grenze` übersteigt: ein Sprung, den der Pegelwechsel hinzufügt. `None`: kein Sprung.
    fn sprung(x: &[f32], ohne: &[f32], von: usize, bis: usize, grenze: f32) -> Option<usize> {
        let bis = bis.min(x.len() / 2).min(ohne.len() / 2);
        (von.max(1)..bis).find(|&f| {
            let d = (x[2 * f] - x[2 * f - 2]).abs();
            let d_ohne = (ohne[2 * f] - ohne[2 * f - 2]).abs();
            d > d_ohne + grenze
        })
    }

    /// Der Klangpegel je Muster gleitet im Render wie live: Muster 1 bei 0 dB, Muster 2 bei −12 dB, ein Ton
    /// über der Kante.
    ///
    /// Kontrollen: An der Kante steht ein Ton, und ein harter Sprung auf ein Viertel an derselben Stelle fände
    /// der Melder aus (2).
    #[test]
    fn klangpegel_je_muster_gleitet_im_render_wie_live() {
        let (mit, ohne) = (klang_pegel_projekt(-12.0), klang_pegel_projekt(0.0));
        let w = (crate::projekt::planung::compile_sequencer_render(&mit, 2, RATE)
            .unwrap()
            .frames
            / 4) as usize;
        // (2) im Render ohne Busse (dort ist der Kanal die letzte Stufe, linear): kein zusätzlicher Sprung.
        let (roh_mit, roh_ohne) = (render_summe(&mit, false), render_summe(&ohne, false));
        let spitze = roh_ohne.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        let an_der_kante = (w.saturating_sub(48)..w + 48)
            .filter_map(|f| roh_ohne.get(2 * f))
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            an_der_kante > 0.05 * spitze,
            "Kontrolle: an der Kante klingt ein Ton ({an_der_kante} bei Spitze {spitze})"
        );
        let grenze = 2e-3 * spitze;
        let von = w.saturating_sub(480);
        assert_eq!(
            sprung(&roh_mit, &roh_ohne, von, w + 4800, grenze),
            None,
            "der Pegelwechsel an der Kante (Frame {w}) springt im Render"
        );
        // Der harte Sprung der Kontrolle sitzt am lautesten Frame gleich hinter der Kante (an einem Nulldurchgang
        // wäre auch ein echter Sprung unsichtbar).
        let k = (w..w + 48)
            .filter(|&f| 2 * f < roh_ohne.len())
            .max_by(|&a, &b| roh_ohne[2 * a].abs().total_cmp(&roh_ohne[2 * b].abs()))
            .unwrap_or(w);
        let mut hart = roh_ohne.clone();
        for x in hart.iter_mut().skip(2 * k) {
            *x *= 0.25;
        }
        assert!(
            sprung(&hart, &roh_ohne, von, w + 4800, grenze).is_some(),
            "Kontrolle: ein harter Sprung auf ein Viertel an der Kante muss auffallen"
        );
        // (1) der Pegel wirkt: das zweite Fenster (nach dem Gleiten) ist deutlich leiser.
        let energie = |x: &[f32], von: usize, bis: usize| -> f64 {
            (von..bis.min(x.len() / 2))
                .map(|f| f64::from(x[2 * f]).powi(2))
                .sum()
        };
        let verhaeltnis =
            energie(&roh_mit, w + w / 8, 2 * w) / energie(&roh_ohne, w + w / 8, 2 * w).max(1e-12);
        assert!(
            verhaeltnis < 0.25,
            "Muster 2 bei -12 dB ist leiser: Energieverhältnis {verhaeltnis}"
        );
        // (3) live gegen Render, mit den Bussen wie der Kantentest des Filters.
        let (render_mit, render_ohne) = (render_summe(&mit, true), render_summe(&ohne, true));
        let (live_mit, live_ohne) = (live_summe(&mit), live_summe(&ohne));
        let n = live_mit
            .len()
            .min(live_ohne.len())
            .min(render_mit.len())
            .min(render_ohne.len());
        assert!(n >= 4 * w, "vier Fenster live: {n} gegen {}", 4 * w);
        let spitze_bus = render_ohne.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let abstand_mit = groesste_abweichung(&live_mit[..n], &render_mit[..n]);
        let abstand_ohne = groesste_abweichung(&live_ohne[..n], &render_ohne[..n]);
        assert!(
            abstand_mit <= abstand_ohne + 2e-4 * spitze_bus,
            "live gegen Render mit Pegelwechsel {abstand_mit}, ohne {abstand_ohne}, Spitze {spitze_bus}"
        );
    }

    /// [`klang_projekt`] mit einer Charon-Note auf Tick 0, nur Muster 1 in der Kette und dem Spurpegel `db` — als
    /// eigener Klang des Musters (`im_muster`) oder als Grundklang der Spur.
    fn tick_null_projekt(db: f64, im_muster: bool) -> Project {
        let mut p = klang_projekt(false);
        let charon = p.tracks.last().unwrap().id.clone();
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.chain.truncate(1);
        let m1 = state.chain[0].pattern_id.clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == m1).unwrap();
        let mut note = muster
            .notes
            .iter()
            .find(|n| n.track_id == charon)
            .unwrap()
            .clone();
        note.id = crate::projekt::ObjectId("note:tick-null".into());
        note.start = crate::projekt::MusicalTime::ticks(0);
        muster.notes.push(note);
        let geraet = crate::projekt::geraete::lesen(&p).unwrap().unwrap().liste[0]
            .id
            .clone();
        let mut tat =
            serde_json::json!({"tat":"geraetWerte","geraet":geraet,"pegelDb":{"bass":db}});
        if im_muster {
            tat["muster"] = serde_json::json!(m1);
        }
        crate::projekt::geraete::tat(&mut p, &tat, 0).expect("Pegel");
        p.validate().unwrap();
        p
    }

    #[test]
    fn ton_auf_tick_null_klingt_im_ersten_durchlauf_im_satz() {
        let (muster, grund) = (
            tick_null_projekt(-12.0, true),
            tick_null_projekt(-12.0, false),
        );
        assert!(crate::projekt::geraete::musterklang::aktiv(&muster));
        assert!(!crate::projekt::geraete::musterklang::aktiv(&grund));
        // Die ersten 50 ms: der Anschlag des Tons auf Tick 0.
        let anschlag = 2 * (RATE as usize / 20);
        let laeufe = || {
            [
                (
                    "Render",
                    render_summe(&muster, false),
                    render_summe(&grund, false),
                ),
                ("live", live_summe(&muster), live_summe(&grund)),
            ]
        };
        for (weg, a, b) in laeufe() {
            let n = a.len().min(b.len());
            let spitze = b[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let erster = b[..anschlag.min(n)]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(
                erster > 0.05 * spitze && spitze > 1e-3,
                "{weg}: Kontrolle, auf Tick 0 klingt ein Ton ({erster} bei Spitze {spitze})"
            );
            let abstand = groesste_abweichung(&a[..anschlag.min(n)], &b[..anschlag.min(n)]);
            assert!(
                abstand <= 1e-4 * spitze,
                "{weg}: der erste Anschlag weicht ab ({abstand} bei Spitze {spitze})"
            );
            let ganz = groesste_abweichung(&a[..n], &b[..n]);
            assert!(
                ganz <= 1e-4 * spitze,
                "{weg}: zwei Durchläufe weichen ab ({ganz} bei Spitze {spitze})"
            );
        }
        crate::audio::KLANG_GLEITET_IMMER.with(|c| c.set(true));
        let vorher = laeufe();
        crate::audio::KLANG_GLEITET_IMMER.with(|c| c.set(false));
        for (weg, a, b) in vorher {
            let n = a.len().min(b.len());
            let spitze = b[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
            let abstand = groesste_abweichung(&a[..anschlag.min(n)], &b[..anschlag.min(n)]);
            assert!(
                abstand > 0.05 * spitze,
                "Kontrolle {weg}: das Gleiten am Planstart muss auffallen ({abstand} bei Spitze {spitze})"
            );
        }
    }

    /// Das Rezept „Knurrend“ ohne die Werte, die es mit den Vorgaben teilt: Mischung 0,6.
    const KNURREND: [(&str, f64); 3] = [
        ("distortionDb", 33.0),
        ("hardness", 0.6),
        ("toneHz", 4_500.0),
    ];

    /// Das Projekt von [`fahrt_projekt`] ohne Fahrt, auf dem Charon der Verzerrer mit der Mischung `mix` und den
    /// Vorgaben, überschrieben mit `werte`; dazu die Stimme des Charon im Rack. Die Prüfung des Projekts muss den
    /// Verzerrer auf der Sequenzerspur annehmen.
    fn verzerrer_projekt(mix: f64, werte: &[(&str, f64)]) -> (Project, usize) {
        use crate::projekt::{Effect, EffectKind, ObjectId};
        let mut p = fahrt_projekt(false);
        let charon = p.tracks.last().unwrap().id.clone();
        let mut parameters =
            crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::DistortionChain);
        for &(name, wert) in werte {
            parameters.insert(name.into(), serde_json::json!(wert));
        }
        p.tracks
            .iter_mut()
            .find(|t| t.id == charon)
            .unwrap()
            .channel
            .effects
            .push(Effect {
                id: ObjectId("fx:saeure".into()),
                kind: EffectKind::DistortionChain,
                enabled: true,
                bypassed: false,
                mix,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters,
            });
        p.validate().unwrap();
        let stimme = besitzerspuren(&p, None)
            .unwrap()
            .iter()
            .position(|t| t.id == charon)
            .unwrap();
        (p, stimme)
    }

    /// Wie [`live_summe`], mit Befehlen hinter dem Klangstapel (Live-Werte an die gebaute Effektfolge).
    fn live_summe_dann(p: &Project, danach: Vec<AudioBefehl>) -> Vec<f32> {
        let mut befehle = stapel(p);
        befehle.extend(danach);
        live_summe_nach(befehle, p, |_| false)
    }

    /// Der Verzerrer auf dem Charon klingt live wie im Render, auch über Live-Werte: Live läuft er in der seriellen
    /// Effektfolge der Stimme, im Render im kanonischen Kanal der Spur — beide hinter dem Kanalzug und vor Fader, Pan und
    /// Sends, mit derselben Kette. Erstens dasselbe Dokument mit dem Rezept „Knurrend“ live gegen den Render. Zweitens
    /// dasselbe Projekt mit den Vorgaben geladen und die Werte von „Knurrend“ als Live-Werte (`effektParam`) in die
    /// gebaute Folge gestellt: Nach ihrer Rampe (30 ms im Vorlauf) klingt es wie „Knurrend“ geladen (−120 dBFS) und wie
    /// der Render von „Knurrend“.
    #[test]
    fn verzerrer_auf_charon_klingt_live_wie_im_render() {
        let (knurr, stimme) = verzerrer_projekt(0.6, &KNURREND);
        let (grund, _) = verzerrer_projekt(0.8, &[]);
        let ohne = fahrt_projekt(false);
        let (live, render) = (live_summe(&knurr), render_summe(&knurr, true));
        let (live_ohne, render_ohne) = (live_summe(&ohne), render_summe(&ohne, true));
        let n = live
            .len()
            .min(render.len())
            .min(live_ohne.len())
            .min(render_ohne.len());
        let spitze = live[..n].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(spitze > 0.05, "Kontrolle gegen Stille: Spitze {spitze}");
        let wirkung_live = groesste_abweichung(&live[..n], &live_ohne[..n]);
        let wirkung_render = groesste_abweichung(&render[..n], &render_ohne[..n]);
        assert!(
            wirkung_live > 0.01 * spitze && wirkung_render > 0.01 * spitze,
            "der Verzerrer muss wirken: live {wirkung_live}, Render {wirkung_render}, Spitze {spitze}"
        );
        let abstand_ohne = groesste_abweichung(&live_ohne[..n], &render_ohne[..n]);
        let erlaubt = 8.0 * abstand_ohne + 2e-4 * spitze;
        let abstand = groesste_abweichung(&live[..n], &render[..n]);
        assert!(
            abstand <= erlaubt,
            "live gegen Render mit Verzerrer {abstand}, ohne {abstand_ohne}, Spitze {spitze}"
        );
        // Live-Werte: die Vorgaben geladen, dann Mischung und die drei Werte von „Knurrend“ in die gebaute Folge.
        let ziel = crate::audio::EffektZiel::Stimme {
            seq_deck: None,
            stimme: stimme as u8,
        };
        // Werte der Hand; an der Kette gehen sie ohne Live-Rampe direkt zu ihr.
        let live_wert = |name: &str, wert: f64| AudioBefehl::EffektParam {
            ziel,
            revision: 1,
            index: 0,
            kennung: crate::audio::effekt_live_kennung(name).unwrap(),
            wert: wert as f32,
            gleiten: true,
        };
        let mut werte = vec![live_wert("mix", 0.6)];
        werte.extend(KNURREND.iter().map(|&(name, wert)| live_wert(name, wert)));
        let gestellt = live_summe_dann(&grund, werte);
        let wie_geladen = groesste_abweichung(&gestellt[..n], &live[..n]);
        assert!(
            wie_geladen <= 2e-6,
            "Live-Werte gegen das geladene Rezept: grösste Abweichung {wie_geladen}"
        );
        let gegen_render = groesste_abweichung(&gestellt[..n], &render[..n]);
        assert!(
            gegen_render <= erlaubt,
            "Live-Werte gegen den Render: {gegen_render}, erlaubt {erlaubt}"
        );
        let vorgaben = live_summe(&grund);
        assert!(
            groesste_abweichung(&vorgaben[..n], &render[..n]) > 0.01 * spitze,
            "Kontrolle: ohne Live-Werte bleibt es bei den Vorgaben"
        );
    }

    /// Ohne Verzerrer bleibt alles Bit für Bit: Ein Verzerrer mit Mischung 0 wird nicht gebaut — der Render ist Bit für
    /// Bit der des Projekts ohne Effekt —, und mit der Kette auf dem Charon bleibt die Summe live bis zu seinem ersten Ton
    /// unberührt (die Kette rechnet in der Stille null und keine andere Spur). Kontrolle: mit Mischung 0,6 weicht der
    /// Render ab, sobald der Charon spielt.
    #[test]
    fn ohne_verzerrer_bleibt_alles_bitgleich() {
        let ohne = fahrt_projekt(false);
        let (null, _) = verzerrer_projekt(0.0, &KNURREND);
        let (knurr, _) = verzerrer_projekt(0.6, &KNURREND);
        let render_ohne = render_summe(&ohne, true);
        let render_null = render_summe(&null, true);
        assert_eq!(render_ohne.len(), render_null.len());
        assert!(
            render_ohne
                .iter()
                .zip(&render_null)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "Mischung 0: der Render ist Bit für Bit der ohne Effekt"
        );
        let render_knurr = render_summe(&knurr, true);
        assert!(
            groesste_abweichung(&render_ohne, &render_knurr) > 1e-3,
            "Kontrolle: mit Mischung 0,6 weicht der Render ab"
        );
        let (live_ohne, live_knurr) = (live_summe(&ohne), live_summe(&knurr));
        let erster_ton = (RATE as usize / 8) * 2;
        assert!(live_ohne.len() > erster_ton && live_knurr.len() > erster_ton);
        assert_eq!(
            groesste_abweichung(&live_ohne[..erster_ton], &live_knurr[..erster_ton]),
            0.0,
            "vor dem ersten Ton des Charon ändert die Kette nichts"
        );
        assert!(
            live_ohne[..erster_ton].iter().any(|x| x.abs() > 0.01),
            "Kontrolle gegen Stille: die Kick klingt vor dem Charon"
        );
    }
}
