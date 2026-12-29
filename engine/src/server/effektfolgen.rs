//! Ein CAS-Weg für Deck- und Stimmeninserts. Keine Datei und kein Schloss im Callback.

use super::state::AppState;
use crate::audio::{EffektZiel, Effektfolge, MAX_KANAL_EFFEKTE, MAX_LIVE_EFFEKTE};
use crate::commands::AudioBefehl;
use crate::projekt::Effect;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use serde_json::json;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Folge {
    pub ziel: EffektZiel,
    pub effekte: Vec<Effect>,
}

/// Ein Ziel im Register.
///
/// Zwei Revisionen: `revision` ist die des Drahts — jede angenommene Änderung zählt sie hoch, und ein Schreiber
/// nennt sie als `erwartet`. `gebaut` ist die Revision der Folge, die im Callback steht: Eine Änderung, die sich
/// nur in Werten unterscheidet, baut nichts neu, sondern schickt die Werte als [`AudioBefehl::EffektParam`] in
/// die gebaute Folge — dann zieht `revision` nach und `gebaut` bleibt.
#[derive(Clone)]
pub(crate) struct Stand {
    folge: Folge,
    revision: u64,
    gebaut: u64,
    klingt: Vec<bool>,
    vorherige_anzahl: usize,
    angewendet: Arc<crate::audio::EffektQuittung>,
    bpm: f64,
}

impl Stand {
    /// Ein frisch gebauter Stand: Drahtrevision gleich Baurevision.
    fn gebaut(
        folge: Folge,
        revision: u64,
        vorherige_anzahl: usize,
        angewendet: Arc<crate::audio::EffektQuittung>,
        bpm: f64,
    ) -> Self {
        Self {
            klingt: crate::audio::klingende_effekte(&folge.effekte),
            folge,
            revision,
            gebaut: revision,
            vorherige_anzahl,
            angewendet,
            bpm,
        }
    }
    fn reserviert(&self) -> usize {
        if self.angewendet.revision.load(Ordering::Acquire) == self.gebaut {
            self.folge.effekte.len()
        } else {
            self.vorherige_anzahl.max(self.folge.effekte.len())
        }
    }
    /// Baut die Folge mit den heutigen Werten unter der Baurevision neu (Gerätewechsel): Live-Werte und der
    /// Platz im Callback bleiben damit gültig.
    pub(super) fn befehl(&self, rate: u32) -> Result<AudioBefehl, String> {
        Ok(AudioBefehl::EffektfolgeSetzen(
            self.folge.ziel,
            Effektfolge::vorbereiten(
                &gespeicherte_livewerte(&self.folge.effekte)?,
                rate,
                self.bpm,
                self.gebaut,
                Arc::clone(&self.angewendet),
            )?,
        ))
    }
    /// Die Werte als Ringbefehle an die gebaute Folge — ein Satz (Tat, Klang- oder Pultladen).
    fn wertbefehle(&self, werte: &[(u8, u8, f32)]) -> Vec<AudioBefehl> {
        werte
            .iter()
            .map(|&(index, kennung, wert)| AudioBefehl::EffektParam {
                ziel: self.folge.ziel,
                revision: self.gebaut,
                index,
                kennung,
                wert,
                gleiten: false,
            })
            .collect()
    }
}

/// Kanonische Rohwerte bleiben gespeichert; die DSP-Klemme gilt nur für den Bau.
pub(super) fn gespeicherte_livewerte(effekte: &[Effect]) -> Result<Vec<Effect>, String> {
    let mut live = effekte.to_vec();
    for e in &mut live {
        if matches!(
            e.kind,
            crate::projekt::EffectKind::Echo | crate::projekt::EffectKind::Hall
        ) && e.length.is_finite()
            && (0.0..=20.0).contains(&e.length)
        {
            e.length = e.length.min(if e.kind == crate::projekt::EffectKind::Echo {
                0.99
            } else {
                1.0
            });
        }
    }
    crate::audio::pruefe_effektfolge(&live)?;
    Ok(live)
}

pub(super) fn pruefe_folgen(folgen: &[Folge]) -> Result<(), String> {
    if folgen.iter().map(|f| f.effekte.len()).sum::<usize>() > MAX_LIVE_EFFEKTE {
        return Err("Livebudget: höchstens 32 Effekte insgesamt".into());
    }
    for (i, f) in folgen.iter().enumerate() {
        if folgen[..i].iter().any(|a| a.ziel == f.ziel) {
            return Err("Effektziel ist doppelt belegt".into());
        }
        if let EffektZiel::Stimme { stimme, .. } = f.ziel
            && usize::from(stimme) >= crate::audio::MAX_STIMMEN
        {
            return Err("Ungültige Stimme".into());
        }
        let _ = gespeicherte_livewerte(&f.effekte)?;
    }
    Ok(())
}

#[derive(Default)]
pub(super) struct Register(Mutex<Vec<Stand>>);

#[derive(Debug, Deserialize)]
#[serde(tag = "tat", rename_all = "camelCase", deny_unknown_fields)]
pub(super) enum Tat {
    EffektAnlegen {
        effekt: Effect,
    },
    EffektSetzen {
        effekt: Effect,
    },
    EffektEntfernen {
        #[serde(rename = "effektId")]
        effekt_id: String,
    },
    EffektVerschieben {
        #[serde(rename = "effektId")]
        effekt_id: String,
        platz: usize,
    },
    /// Ein zielgebundener Undo-Schritt, immer mit erwarteter Revision.
    FolgeErsetzen {
        effekte: Vec<Effect>,
    },
}

fn aendere(alt: &[Effect], tat: Tat) -> Result<Vec<Effect>, String> {
    let mut neu = alt.to_vec();
    match tat {
        Tat::EffektAnlegen { effekt } => {
            if neu.iter().any(|e| e.id == effekt.id) {
                return Err("Effektkennung ist schon belegt".into());
            }
            neu.push(effekt);
        }
        Tat::EffektSetzen { effekt } => {
            let ziel = neu
                .iter_mut()
                .find(|e| e.id == effekt.id)
                .ok_or("Effekt gehört nicht zu diesem Kanal")?;
            if ziel.kind != effekt.kind {
                return Err("Die Effektart einer Instanz bleibt unverändert".into());
            }
            *ziel = effekt;
        }
        Tat::EffektEntfernen { effekt_id } => {
            let index = neu
                .iter()
                .position(|e| e.id.0 == effekt_id)
                .ok_or("Effekt gehört nicht zu diesem Kanal")?;
            neu.remove(index);
        }
        Tat::EffektVerschieben { effekt_id, platz } => {
            if !(1..=neu.len()).contains(&platz) {
                return Err("Effektplatz zählt ab eins innerhalb der Folge".into());
            }
            let index = neu
                .iter()
                .position(|e| e.id.0 == effekt_id)
                .ok_or("Effekt gehört nicht zu diesem Kanal")?;
            let effekt = neu.remove(index);
            neu.insert(platz - 1, effekt);
        }
        Tat::FolgeErsetzen { effekte } => neu = effekte,
    }
    crate::audio::pruefe_effektfolge(&neu)?;
    Ok(neu)
}

impl Register {
    pub(super) fn deck_sequenzer_gewechselt(&self, deck: crate::deck::DeckId) {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).retain(
            |s| !matches!(s.folge.ziel, EffektZiel::Stimme {seq_deck:Some(d),..} if d==deck),
        );
    }
    pub(super) fn snapshot(&self) -> Vec<Folge> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .map(|s| s.folge.clone())
            .collect()
    }
    pub(super) fn effekte(&self, ziel: EffektZiel) -> Vec<Effect> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|s| s.folge.ziel == ziel)
            .map_or_else(Vec::new, |s| s.folge.effekte.clone())
    }
    /// Ob eine Deckfolge mit Effekten im Register steht — nur sie folgt dem Tempo ihres Decks.
    fn hat_deckfolgen(&self) -> bool {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .any(|s| matches!(s.folge.ziel, EffektZiel::Deck { .. }) && !s.folge.effekte.is_empty())
    }
    pub(super) fn wiederaufbau(&self) -> Vec<Stand> {
        self.0.lock().unwrap_or_else(|p| p.into_inner()).clone()
    }
    pub(super) fn vorbereite(
        &self,
        folgen: Vec<Folge>,
        rate: u32,
        bpm: f64,
    ) -> Result<(Vec<AudioBefehl>, Vec<Stand>), String> {
        pruefe_folgen(&folgen)?;
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let total = folgen
            .iter()
            .map(|f| {
                f.effekte.len().max(
                    b.iter()
                        .find(|s| s.folge.ziel == f.ziel)
                        .map_or(0, Stand::reserviert),
                )
            })
            .sum::<usize>()
            + b.iter()
                .filter(|s| !folgen.iter().any(|f| f.ziel == s.folge.ziel))
                .map(Stand::reserviert)
                .sum::<usize>();
        if total > MAX_LIVE_EFFEKTE {
            return Err("Livebudget: höchstens 32 Effekte insgesamt".into());
        }
        let mut staende = Vec::new();
        let mut befehle = Vec::new();
        for folge in folgen {
            // Gleich heisst hier: dieselben Effekte Feld für Feld. Das Tempo baut nichts neu — die Folge im Callback
            // folgt ihm über `Sequenzer::setze_bpm`; der Stand merkt es sich für den Bericht und den Gerätewechsel.
            match b.iter().find(|s| s.folge.ziel == folge.ziel) {
                Some(s) if s.folge.effekte == folge.effekte => {
                    let mut gleich = s.clone();
                    gleich.bpm = bpm;
                    staende.push(gleich);
                    continue;
                }
                // Nichts im Callback und nichts zu bauen: Eine leere Folge auf einem leeren Ziel ändert keinen Ton.
                None if folge.effekte.is_empty() => continue,
                _ => {}
            }
            // Neue Eingaben verlangen eine Echozeit, die in den Ring passt.
            crate::audio::pruefe_effektfolge_echozeit(&folge.effekte, bpm)?;
            // Nur Werte geändert: kein Bau, keine Blende. Die Werte gehen als Live-Werte in die gebaute Folge —
            // auch während ihre Einblende noch läuft (der Callback setzt sie dann in die wartende) —, und die Fahne
            // klingt weiter.
            if let Some(s) = b.iter().find(|s| s.folge.ziel == folge.ziel)
                && let Some(werte) =
                    crate::audio::effekt_nur_werte(&s.folge.effekte, &s.klingt, &folge.effekte)
            {
                befehle.extend(s.wertbefehle(&werte));
                let mut neu = s.clone();
                neu.revision = s
                    .revision
                    .checked_add(1)
                    .ok_or("Effektrevision ist ausgeschöpft")?;
                neu.folge = folge;
                neu.bpm = bpm;
                staende.push(neu);
                continue;
            }
            if b.iter().any(|s| {
                s.folge.ziel == folge.ziel
                    && s.reserviert() > 0
                    && s.angewendet.revision.load(Ordering::Acquire) != s.gebaut
            }) {
                return Err(
                    "Vorheriger Effektumbau ist noch unterwegs; gleich erneut versuchen".into(),
                );
            }
            let revision = b
                .iter()
                .find(|s| s.folge.ziel == folge.ziel)
                .map_or(0, |s| s.revision)
                .checked_add(1)
                .ok_or("Effektrevision ist ausgeschöpft")?;
            let vorherige_anzahl = b
                .iter()
                .find(|s| s.folge.ziel == folge.ziel)
                .map_or(0, Stand::reserviert);
            let s = Stand::gebaut(folge, revision, vorherige_anzahl, Arc::default(), bpm);
            befehle.push(s.befehl(rate)?);
            staende.push(s);
        }
        Ok((befehle, staende))
    }
    pub(super) fn merke(&self, staende: Vec<Stand>) {
        let mut b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        for s in staende {
            if let Some(alt) = b.iter_mut().find(|a| a.folge.ziel == s.folge.ziel) {
                *alt = s;
            } else {
                b.push(s);
            }
        }
    }
    fn bericht(&self, ziel: EffektZiel, stream: Option<u64>) -> serde_json::Value {
        let b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let s = b.iter().find(|s| s.folge.ziel == ziel);
        json!({"ziel":ziel,"revision":s.map_or(0, |s| s.revision),
            "angewendet":stream.is_some() && s.is_none_or(|s| s.angewendet.revision.load(Ordering::Acquire)==s.gebaut
                && Some(s.angewendet.stream.load(Ordering::Relaxed))==stream),
            "streamGeneration":stream,"effekte":s.map_or(&[][..], |s| s.folge.effekte.as_slice()),
            "bpm":s.map(|s| s.bpm),"maxJeKanal":MAX_KANAL_EFFEKTE,"maxGesamt":MAX_LIVE_EFFEKTE,
            "weg":match ziel { EffektZiel::Deck{..}=>"EQ/Filter → Insert → Effektfolge → PFL → Fader → Crossfader → Send",
                EffektZiel::Stimme{..}=>"Stimmenzug → Effektfolge → Stimmenfader → paralleler Send" },
            "umbau":"10 ms aus, Tausch, 10 ms ein; alte Effektfahne wird ausgeblendet"})
    }
}

#[derive(Deserialize)]
pub(super) struct Anfrage {
    token: String,
    ziel: String,
}
#[derive(Deserialize)]
pub(super) struct Zugang {
    token: String,
}
#[derive(Deserialize)]
pub(super) struct Wunsch {
    ziel: EffektZiel,
    erwartet: u64,
    #[serde(rename = "streamGeneration")]
    stream: u64,
    #[serde(flatten)]
    tat: Tat,
}

fn pruefe_ziel(state: &AppState, ziel: EffektZiel) -> Result<(), String> {
    match ziel {
        EffektZiel::Deck { deck } => {
            if deck.index() >= state.aktive_kanaele() {
                return Err("Dieser Deckkanal ist ausgeschaltet".into());
            }
        }
        EffektZiel::Stimme { stimme, seq_deck } => {
            let adresse = ziel.adresse().ok_or("Sequenzeradresse fehlt")?;
            if usize::from(stimme) >= crate::audio::MAX_STIMMEN
                || stimme >= state.seq(adresse).seq_stimmen()
            {
                return Err("Diese Sequenzerstimme ist ausgeschaltet".into());
            }
            if let Some(deck) = seq_deck
                && (deck.index() >= state.aktive_kanaele()
                    || state.deck_inhalt(deck) != super::protocol::Deckinhalt::Sequenzer)
            {
                return Err("Dieses Deck trägt keinen aktiven Sequenzer".into());
            }
        }
    }
    Ok(())
}

pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let Ok(ziel) = serde_json::from_str::<EffektZiel>(&a.ziel) else {
        return (StatusCode::BAD_REQUEST, "Ungültiges Effektziel").into_response();
    };
    let stream = state.audio().as_ref().map(|a| a.stream_generation());
    (
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(state.effektfolgen.bericht(ziel, stream)),
    )
        .into_response()
}

pub(super) async fn schreiben(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Zugang>,
    axum::Json(w): axum::Json<Wunsch>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let ziel = w.ziel;
    match uebernehme(&state, w) {
        Ok(()) => {
            let stream = state.audio().as_ref().map(|a| a.stream_generation());
            (
                [(header::CACHE_CONTROL, "no-store")],
                axum::Json(state.effektfolgen.bericht(ziel, stream)),
            )
                .into_response()
        }
        Err((code, e)) => (code, e).into_response(),
    }
}

/// Eine Absage aus dem Inhalt des Wunschs oder dem Stand des Registers: 409, neu lesen.
fn konflikt(grund: impl Into<String>) -> (StatusCode, String) {
    (StatusCode::CONFLICT, grund.into())
}

/// Nimmt einen Wunsch an: prüfen, bauen, senden, merken.
///
/// Die Spiegelfolge bleibt gehalten: Unter ihr ändert niemand das Register (Live-Bearbeitung, Klangladen, Pulte und
/// der Deckinhalt schreiben alle unter ihr) und kein Gerätewechsel den Stream — die Revision wird beim Senden
/// trotzdem noch einmal verglichen. Ein voller Ring ist 503, keine Konfliktmeldung.
fn uebernehme(state: &AppState, w: Wunsch) -> Result<(), (StatusCode, String)> {
    state.in_audio_spiegel_folge(|| {
        pruefe_ziel(state, w.ziel).map_err(konflikt)?;
        let bpm = match w.ziel {
            EffektZiel::Deck { deck } => state.echo_zeitbasis(deck).1,
            EffektZiel::Stimme { .. } => state
                .seq(w.ziel.adresse().ok_or_else(|| konflikt("Adresse fehlt"))?)
                .seq_bpm(),
        }
        .clamp(20.0, 300.0);
        // Rate und Stream kurz lesen; der Griff fällt vor dem Bau.
        let rate = {
            let griff = state.audio();
            let audio = griff
                .as_ref()
                .ok_or_else(|| konflikt("Audio ist nicht bereit"))?;
            if audio.stream_generation() != w.stream {
                return Err(konflikt("Audiostream wurde gewechselt; Effekte neu lesen"));
            }
            audio.abtastrate
        };
        let (neu, revision, vorherige_anzahl) = {
            let b = state
                .effektfolgen
                .0
                .lock()
                .unwrap_or_else(|p| p.into_inner());
            let alt = b.iter().find(|s| s.folge.ziel == w.ziel);
            if alt.map_or(0, |s| s.revision) != w.erwartet {
                return Err(konflikt("Effektfolge wurde inzwischen geändert; neu lesen"));
            }
            let neu = aendere(alt.map_or(&[], |s| &s.folge.effekte), w.tat).map_err(konflikt)?;
            // Nur Werte: ohne Bau — auch während eines laufenden Umbaus, denn die Werte gehen in die Folge,
            // die der Callback gerade einblendet.
            if alt.is_some_and(|s| {
                crate::audio::effekt_nur_werte(&s.folge.effekte, &s.klingt, &neu).is_some()
            }) {
                drop(b);
                crate::audio::pruefe_effektfolge_echozeit(&neu, bpm).map_err(konflikt)?;
                return uebernehme_werte(state, w.ziel, w.erwartet, w.stream, neu);
            }
            if alt.is_some_and(|s| {
                s.reserviert() > 0 && s.angewendet.revision.load(Ordering::Acquire) != s.gebaut
            }) {
                return Err(konflikt(
                    "Der vorherige Effektumbau ist noch unterwegs; gleich neu lesen",
                ));
            }
            let vorherige_anzahl = alt.map_or(0, Stand::reserviert);
            let total = neu.len().max(vorherige_anzahl)
                + b.iter()
                    .filter(|s| s.folge.ziel != w.ziel)
                    .map(Stand::reserviert)
                    .sum::<usize>();
            if total > MAX_LIVE_EFFEKTE {
                return Err(konflikt("Livebudget: höchstens 32 Effekte insgesamt"));
            }
            let revision = w
                .erwartet
                .checked_add(1)
                .ok_or_else(|| konflikt("Effektrevision ist ausgeschöpft"))?;
            (neu, revision, vorherige_anzahl)
        };
        crate::audio::pruefe_effektfolge_echozeit(&neu, bpm).map_err(konflikt)?;
        let angewendet = Arc::new(crate::audio::EffektQuittung::default());
        let vorbereitet = Effektfolge::vorbereiten(&neu, rate, bpm, revision, angewendet.clone())
            .map_err(konflikt)?;
        let griff = state.audio();
        let audio = griff
            .as_ref()
            .ok_or_else(|| konflikt("Audio ist nicht bereit"))?;
        if audio.stream_generation() != w.stream || audio.abtastrate != rate {
            return Err(konflikt("Audiostream wurde gewechselt; Effekte neu lesen"));
        }
        let mut b = state
            .effektfolgen
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let index = b.iter().position(|s| s.folge.ziel == w.ziel);
        if index.map_or(0, |i| b[i].revision) != w.erwartet {
            return Err(konflikt("Effektfolge wurde inzwischen geändert; neu lesen"));
        }
        if !audio.sende(AudioBefehl::EffektfolgeSetzen(w.ziel, vorbereitet)) {
            return Err((
                StatusCode::SERVICE_UNAVAILABLE,
                "Befehlspuffer voll; Folge unverändert".into(),
            ));
        }
        let stand = Stand::gebaut(
            Folge {
                ziel: w.ziel,
                effekte: neu,
            },
            revision,
            vorherige_anzahl,
            angewendet,
            bpm,
        );
        if let Some(i) = index {
            b[i] = stand;
        } else {
            b.push(stand);
        }
        Ok(())
    })
}

/// Der Wertezweig von [`uebernehme`]: unter der Spiegelfolge, mit Audio-Griff und Register in der Reihenfolge des
/// Bauwegs. Die Werte werden unter dem Registerschloss noch einmal gegen den heutigen Stand gerechnet — ein
/// Live-Wert dazwischen hat dort vielleicht schon einen Wert gestellt —, gehen alle oder keiner in den Ring, und
/// danach zählt die Drahtrevision; die Baurevision und die Quittung bleiben.
fn uebernehme_werte(
    state: &AppState,
    ziel: EffektZiel,
    erwartet: u64,
    stream: u64,
    neu: Vec<Effect>,
) -> Result<(), (StatusCode, String)> {
    let griff = state.audio();
    let audio = griff
        .as_ref()
        .ok_or_else(|| konflikt("Audio ist nicht bereit"))?;
    if audio.stream_generation() != stream {
        return Err(konflikt("Audiostream wurde gewechselt; Effekte neu lesen"));
    }
    let mut b = state
        .effektfolgen
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    let s = b
        .iter_mut()
        .find(|s| s.folge.ziel == ziel && s.revision == erwartet)
        .ok_or_else(|| konflikt("Effektfolge wurde inzwischen geändert; neu lesen"))?;
    let werte = crate::audio::effekt_nur_werte(&s.folge.effekte, &s.klingt, &neu)
        .ok_or_else(|| konflikt("Effektfolge wurde inzwischen geändert; neu lesen"))?;
    let befehle = s.wertbefehle(&werte);
    if !befehle.is_empty() && !audio.sende_alle(befehle) {
        return Err((
            StatusCode::SERVICE_UNAVAILABLE,
            "Befehlspuffer voll; Folge unverändert".into(),
        ));
    }
    s.revision = erwartet
        .checked_add(1)
        .ok_or_else(|| konflikt("Effektrevision ist ausgeschöpft"))?;
    s.folge.effekte = neu;
    Ok(())
}

/// Ein Live-Wert vom Draht: ein Parameter eines Effekts der laufenden Folge, je Bild einer Hand. Der Steuerpfad
/// löst Effektkennung und Parametername auf, prüft den Wert wie eine Tat (dieselbe Prüfung der Folge, bei Beats auch
/// die Echozeit) und legt einen Ringbefehl mit der Baurevision, dem Platz unter den gebauten Effekten und der
/// Kennung in den Ring. Kein Bau, kein Klonen der Folge, keine Datei, kein Rückgängig-Schritt; das Register spiegelt
/// den Wert (ohne die Drahtrevision zu zählen), damit ein späteres Behalten mit denselben Werten nichts mehr zu tun
/// hat.
pub(super) fn live_wert(
    state: &AppState,
    ziel: EffektZiel,
    effekt: &str,
    param: &str,
    wert: f64,
    revision: Option<u64>,
    griff: Option<bool>,
) -> Result<(), (super::protocol::ErrorCode, String)> {
    use super::protocol::ErrorCode;
    let schlecht = |satz: String| (ErrorCode::BadRequest, satz);
    let Some(kennung) = crate::audio::effekt_live_kennung(param) else {
        return Err(schlecht(format!(
            "{param} ist kein Live-Parameter; erlaubt sind {}",
            crate::audio::EFFEKT_LIVE_PARAMETER.join(", ")
        )));
    };
    if !wert.is_finite() {
        return Err(schlecht(format!("{param}: Wert ist keine endliche Zahl")));
    }
    state.in_audio_spiegel_folge(|| {
        pruefe_ziel(state, ziel).map_err(schlecht)?;
        // Nicht `griff`: So heisst hier der Griff der Hand (gehalten oder losgelassen).
        let ausgabe = state.audio();
        let audio = ausgabe.as_ref().ok_or_else(|| {
            (
                ErrorCode::KeinAudio,
                "Audio-Ausgabe läuft nicht".to_string(),
            )
        })?;
        let mut b = state
            .effektfolgen
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        let s = b
            .iter_mut()
            .find(|s| s.folge.ziel == ziel)
            .ok_or_else(|| schlecht("Auf diesem Ziel liegt keine Effektfolge".into()))?;
        if revision.is_some_and(|r| r != s.revision) {
            return Err((
                ErrorCode::Verworfen,
                "Effektfolge wurde inzwischen geändert; neu lesen".into(),
            ));
        }
        let platz = s
            .folge
            .effekte
            .iter()
            .position(|e| e.id.0 == effekt)
            .ok_or_else(|| schlecht(format!("Effekt {effekt} gehört nicht zu dieser Folge")))?;
        let mut kandidat = s.folge.effekte[platz].clone();
        crate::audio::setze_effekt_live_wert(&mut kandidat, kennung, wert).map_err(schlecht)?;
        gespeicherte_livewerte(std::slice::from_ref(&kandidat)).map_err(schlecht)?;
        if param == "beats" {
            crate::audio::pruefe_effektfolge_echozeit(std::slice::from_ref(&kandidat), s.bpm)
                .map_err(schlecht)?;
        }
        if s.klingt.get(platz).copied().unwrap_or(false) {
            let index = s.klingt[..platz].iter().filter(|k| **k).count() as u8;
            // Ein Wert der Hand: Er gleitet über den Abstand der Werte.
            if !audio.sende(AudioBefehl::EffektParam {
                ziel,
                revision: s.gebaut,
                index,
                kennung: if griff == Some(false) {
                    kennung | crate::audio::EFFEKT_LOSLASSEN
                } else {
                    kennung
                },
                wert: wert as f32,
                gleiten: true,
            }) {
                return Err((
                    ErrorCode::Ueberlastet,
                    "Befehlspuffer voll; der nächste Wert ersetzt diesen".into(),
                ));
            }
        } else if param == "mix" && kandidat.enabled && !kandidat.bypassed && kandidat.mix > 0.0 {
            return Err((
                ErrorCode::Verworfen,
                "Die Mischung stand auf null: Der Effekt wird beim Loslassen eingesetzt".into(),
            ));
        }
        s.folge.effekte[platz] = kandidat;
        Ok(())
    })
}

/// Ein Wächter für alle Deckwege; das Tempo kommt vor dem Audio-Lesegriff.
///
/// Ohne Deckfolge keine Spiegelfolge. Steht keine Deckfolge mit Effekten im Register, gibt es kein Tempo
/// nachzuführen.
pub(super) fn tempo_tick(state: &AppState) {
    if !state.effektfolgen.hat_deckfolgen() {
        return;
    }
    state.in_audio_spiegel_folge(|| {
        let tempi: Vec<_> = crate::deck::DeckId::alle()
            .into_iter()
            .map(|deck| (deck, state.echo_zeitbasis(deck).1.clamp(20.0, 300.0)))
            .collect();
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return;
        };
        let mut b = state
            .effektfolgen
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner());
        for (deck, bpm) in tempi {
            if let Some(s) = b
                .iter_mut()
                .find(|s| s.folge.ziel == EffektZiel::Deck { deck })
                && (s.bpm - bpm).abs() > 0.0001
                && audio.sende(AudioBefehl::EffektfolgeTempo(deck, bpm))
            {
                s.bpm = bpm;
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{EffectKind, ObjectId, Parameters};
    fn echo(id: &str) -> Effect {
        Effect {
            id: ObjectId(id.into()),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 1.0,
            length: 0.4,
            damping: 0.5,
            parameters: Parameters::new(),
        }
    }
    #[test]
    fn zwei_gleiche_arten_behalten_beim_sortieren_ihre_identitaet() {
        let neu = aendere(
            &[echo("a"), echo("b")],
            Tat::EffektVerschieben {
                effekt_id: "a".into(),
                platz: 2,
            },
        )
        .unwrap();
        assert_eq!(
            neu.iter().map(|e| e.id.0.as_str()).collect::<Vec<_>>(),
            ["b", "a"]
        );
        assert!(
            aendere(
                &neu,
                Tat::EffektEntfernen {
                    effekt_id: "fremd".into()
                }
            )
            .is_err()
        );
        assert!(
            aendere(
                &neu,
                Tat::EffektVerschieben {
                    effekt_id: "a".into(),
                    platz: 0
                }
            )
            .is_err()
        );
    }

    #[test]
    fn alte_echo_rohwerte_werden_nur_im_bau_begrenzt() {
        let mut alt = echo("alt");
        alt.length = 2.0;
        let live = gespeicherte_livewerte(std::slice::from_ref(&alt)).unwrap();
        assert_eq!(live[0].length, 0.99);
        assert_eq!(alt.length, 2.0);
        assert!(crate::audio::pruefe_effektfolge(&[alt]).is_err());
    }

    #[test]
    fn budget_absage_und_zielbesitz_aendern_den_spiegel_nicht() {
        let register = Register::default();
        let folgen = crate::deck::DeckId::alle()
            .into_iter()
            .take(5)
            .map(|deck| Folge {
                ziel: EffektZiel::Deck { deck },
                effekte: (0..8).map(|i| echo(&format!("fx:{i}"))).collect(),
            })
            .collect();
        assert!(register.vorbereite(folgen, 48_000, 120.0).is_err());
        assert!(register.snapshot().is_empty());
        register.merke(
            crate::deck::DeckId::alle()
                .into_iter()
                .take(4)
                .map(|deck| {
                    Stand::gebaut(
                        Folge {
                            ziel: EffektZiel::Deck { deck },
                            effekte: Vec::new(),
                        },
                        1,
                        8,
                        Arc::default(),
                        120.0,
                    )
                })
                .collect(),
        );
        let deck = crate::deck::DeckId::neu(4).unwrap();
        assert!(
            register
                .vorbereite(
                    vec![Folge {
                        ziel: EffektZiel::Deck { deck },
                        effekte: vec![echo("neu")]
                    }],
                    48_000,
                    120.0
                )
                .is_err()
        );
        assert!(
            pruefe_folgen(&[Folge {
                ziel: EffektZiel::Stimme {
                    seq_deck: None,
                    stimme: u8::MAX
                },
                effekte: Vec::new()
            }])
            .is_err()
        );
    }

    #[test]
    fn drahtabsicht_traegt_revision_stream_und_geschlossene_parameter() {
        let w: Wunsch=serde_json::from_value(json!({"ziel":{"art":"deck","deck":"a"},
            "erwartet":4,"streamGeneration":7,"tat":"effektVerschieben","effektId":"fx:a","platz":2})).unwrap();
        assert_eq!(w.erwartet, 4);
        assert_eq!(w.stream, 7);
        assert!(serde_json::from_value::<Wunsch>(json!({"ziel":{"art":"deck","deck":"a"},
            "erwartet":4,"streamGeneration":7,"tat":"effektVerschieben","effektId":"fx:a","platz":2,"fremd":1})).is_err());
    }

    /// Die 64 Stimmen einer Klangübernahme, nur Stimme 0 mit Effekten — so reicht der Klangladen sie herein.
    fn klangfolgen(effekte_0: &[Effect]) -> Vec<Folge> {
        (0..crate::audio::MAX_STIMMEN as u8)
            .map(|stimme| Folge {
                ziel: EffektZiel::Stimme {
                    seq_deck: None,
                    stimme,
                },
                effekte: if stimme == 0 {
                    effekte_0.to_vec()
                } else {
                    Vec::new()
                },
            })
            .collect()
    }

    /// Ein Echo mit hörbarer Fahne: volle Mischung, eine Achtel, deutliche Rückkopplung.
    fn fahnen_echo() -> Effect {
        let mut e = echo("fx:fahne");
        e.mix = 1.0;
        e.beats = 0.5;
        e.length = 0.6;
        e.damping = 0.1;
        e
    }

    /// Wie der Callback eine angewendete Folge quittiert — hier von Hand, ohne Callback.
    fn alles_quittiert(register: &Register) {
        for s in register.0.lock().unwrap().iter() {
            s.angewendet.revision.store(s.gebaut, Ordering::Release);
        }
    }

    /// Der echte Mixer quittiert; der Test schreibt keine Quittungs-Atomic.
    #[test]
    fn klanguebernahme_im_stand_erlaubt_den_naechsten_effektumbau() {
        let register = Register::default();
        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        let mut block = [0.0; 128];
        for revision in 1..=3 {
            // Eine neue Kennung je Runde. Ein Wert allein baut nichts.
            let mut effekt = fahnen_echo();
            effekt.id = ObjectId(format!("fx:fahne-{revision}"));
            let (befehle, staende) = register
                .vorbereite(klangfolgen(&[effekt]), 48_000, 128.0)
                .expect("der vorige Umbau ist im Stand wirklich quittiert");
            assert_eq!(befehle.len(), 1);
            register.merke(staende);
            for befehl in befehle {
                drop(mixer.befehl(befehl));
            }
            mixer.rendere(&mut block, 2);
            assert!(!mixer.sequenzer_zustand().0);
            let bericht = register.bericht(
                EffektZiel::Stimme {
                    seq_deck: None,
                    stimme: 0,
                },
                Some(0),
            );
            assert_eq!(bericht["revision"], revision);
            assert_eq!(bericht["angewendet"], true, "{bericht}");
            assert!(block.iter().all(|s| *s == 0.0));
            // Derselbe Abfallweg wie im Callback, Drop nur im Steuerpfad.
            let alt = mixer.effektfolgen_abfall();
            assert_eq!(alt.is_some(), revision > 1);
            drop(alt);
        }
    }

    /// Ein Wert zählt die Drahtrevision, nicht die gebaute Folge.
    #[test]
    fn nach_einem_wert_geht_der_naechste_umbau() {
        let register = Register::default();
        let uebernimm = |kennung: &str, mix: f64| {
            let mut effekt = fahnen_echo();
            effekt.id = ObjectId(kennung.into());
            effekt.mix = mix;
            let (befehle, staende) = register.vorbereite(klangfolgen(&[effekt]), 48_000, 120.0)?;
            register.merke(staende);
            Ok::<usize, String>(befehle.len())
        };
        assert_eq!(uebernimm("fx:a", 1.0), Ok(1));
        alles_quittiert(&register);
        assert_eq!(uebernimm("fx:a", 0.4), Ok(1), "nur ein Wert");
        assert_eq!(uebernimm("fx:b", 0.4), Ok(1), "der Umbau nach dem Wert");
        assert!(uebernimm("fx:c", 0.4).is_err(), "noch nicht quittiert");
    }

    /// Eine unveränderte Folge bekommt keinen Befehl.
    #[test]
    fn zusatz_unveraenderte_folgen_bekommen_keinen_befehl() {
        let register = Register::default();
        let (befehle, staende) = register
            .vorbereite(klangfolgen(&[fahnen_echo()]), 48_000, 120.0)
            .unwrap();
        assert_eq!(
            befehle.len(),
            1,
            "nur die Stimme mit Effekten wird gebaut, nicht alle 64"
        );
        register.merke(staende);
        alles_quittiert(&register);
        let (befehle, staende) = register
            .vorbereite(klangfolgen(&[fahnen_echo()]), 48_000, 126.0)
            .unwrap();
        assert!(
            befehle.is_empty(),
            "eine unveränderte Übernahme schickt {} Befehle",
            befehle.len()
        );
        register.merke(staende);
        assert_eq!(
            register.wiederaufbau()[0].bpm,
            126.0,
            "das Tempo der Übernahme steht im Stand, ohne Neubau"
        );
        let mut anders = fahnen_echo();
        anders.mix = 0.4;
        let (befehle, _) = register
            .vorbereite(klangfolgen(&[anders]), 48_000, 126.0)
            .unwrap();
        assert_eq!(
            befehle.len(),
            1,
            "genau die geänderte Stimme bekommt einen Befehl"
        );
        assert!(
            matches!(befehle[0], AudioBefehl::EffektParam { .. }),
            "ein Wert, kein Umbau"
        );
        // Acht Beats bei 120 BPM sind vier Sekunden — der Ring fasst zwei.
        let mut lang = fahnen_echo();
        lang.beats = 8.0;
        let absage = Register::default()
            .vorbereite(klangfolgen(&[lang]), 48_000, 120.0)
            .err()
            .expect("vier Sekunden Echo werden abgesagt");
        assert!(absage.contains("Echo"), "{absage}");
    }

    /// Eine Fahne klingt über eine Übernahme hinweg weiter. Am tatsächlichen Mixer: Die Kick schlägt mit Echo auf
    /// Stimme 0 an, dann kommt eine unveränderte Übernahme. Der Ausgang ist Bit für Bit der eines Mixers ohne
    /// Übernahme — auch wenn dieselbe Folge doch neu gebaut und gesendet wird, denn der klingende Kern zieht um.
    #[test]
    fn zusatz_fahne_klingt_ueber_eine_uebernahme_weiter() {
        use crate::audio::{Mixer, Stimme};
        use crate::commands::{SeqBefehl, Seqadresse};
        let starte = |mit_echo: bool| {
            let register = Register::default();
            let (befehle, staende) = register
                .vorbereite(klangfolgen(&[fahnen_echo()]), 48_000, 120.0)
                .unwrap();
            register.merke(staende);
            alles_quittiert(&register);
            let mut mixer = Mixer::neu(48_000.0);
            for b in befehle.into_iter().filter(|_| mit_echo) {
                drop(mixer.befehl(b));
            }
            drop(mixer.befehl(SeqBefehl::Schritt(Stimme::Kick, 0, true).an(Seqadresse::Global)));
            drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
            (register, mixer)
        };
        let rendere = |mixer: &mut Mixer, bloecke: usize| {
            let mut pcm = vec![0.0f32; 480 * 2 * bloecke];
            for block in pcm.chunks_mut(480 * 2) {
                mixer.rendere(block, 2);
            }
            pcm
        };
        let (_, mut ohne) = starte(true);
        let (register, mut mit) = starte(true);
        let (_, mut neu_gebaut) = starte(true);
        let (_, mut trocken) = starte(false);
        // Bis in die Fahne hinein: 0,3 s.
        for m in [&mut ohne, &mut mit, &mut neu_gebaut, &mut trocken] {
            let _ = rendere(m, 30);
        }
        let (befehle, staende) = register
            .vorbereite(klangfolgen(&[fahnen_echo()]), 48_000, 120.0)
            .unwrap();
        register.merke(staende);
        for b in befehle {
            drop(mit.befehl(b));
        }
        let neu =
            Effektfolge::vorbereiten(&[fahnen_echo()], 48_000, 120.0, 2, Arc::default()).unwrap();
        drop(neu_gebaut.befehl(AudioBefehl::EffektfolgeSetzen(
            EffektZiel::Stimme {
                seq_deck: None,
                stimme: 0,
            },
            neu,
        )));
        let a = rendere(&mut ohne, 40);
        let b = rendere(&mut mit, 40);
        let c = rendere(&mut neu_gebaut, 40);
        let d = rendere(&mut trocken, 40);
        assert!(
            a.iter().any(|x| x.abs() > 1e-3),
            "Kontrolle: In diesem Fenster klingt die Fahne"
        );
        assert!(
            a.iter().zip(&b).all(|(x, y)| x.to_bits() == y.to_bits()),
            "die unveränderte Übernahme hat den Ausgang verändert"
        );
        assert!(
            a.iter().zip(&c).all(|(x, y)| x.to_bits() == y.to_bits()),
            "dieselbe Folge, neu gebaut, hat den Ausgang verändert"
        );
        let abweichung = a
            .iter()
            .zip(&d)
            .map(|(x, y)| (x - y).abs())
            .fold(0.0f32, f32::max);
        assert!(
            abweichung > 1e-3,
            "Kontrolle: Ohne Echo klingt es anders (Abweichung {abweichung})"
        );
    }

    /// Ein voller Ring ist 503, und nichts ändert sich.
    #[test]
    fn voller_ring_ist_503_und_der_spiegel_bleibt() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(8);
        let stream = state.audio().as_ref().unwrap().stream_generation();
        {
            let griff = state.audio();
            let audio = griff.as_ref().unwrap();
            let mut gesendet = 0;
            while audio.sende(AudioBefehl::KanaeleSetzen(2)) && gesendet < 10_000 {
                gesendet += 1;
            }
            assert!(gesendet < 10_000, "der Ring läuft voll");
        }
        let wunsch = Wunsch {
            ziel: EffektZiel::Deck {
                deck: crate::deck::DeckId::A,
            },
            erwartet: 0,
            stream,
            tat: Tat::EffektAnlegen {
                effekt: echo("fx:a"),
            },
        };
        let (code, grund) = uebernehme(&state, wunsch).unwrap_err();
        assert_eq!(code, StatusCode::SERVICE_UNAVAILABLE, "{grund}");
        assert!(
            state.effektfolgen.snapshot().is_empty(),
            "nichts im Spiegel"
        );
        // Kontrolle: Ein veralteter Stand bleibt 409.
        let veraltet = Wunsch {
            ziel: EffektZiel::Deck {
                deck: crate::deck::DeckId::A,
            },
            erwartet: 3,
            stream,
            tat: Tat::EffektAnlegen {
                effekt: echo("fx:a"),
            },
        };
        assert_eq!(
            uebernehme(&state, veraltet).unwrap_err().0,
            StatusCode::CONFLICT
        );
    }

    /// Ohne Deckfolge nimmt der Tempowächter keine Spiegelfolge. Das Register wird kurz gelesen. Die Spiegelfolge ist von einem anderen
    /// Faden gehalten — der Wächter kehrt trotzdem sofort zurück.
    #[test]
    fn tempowaechter_ohne_deckfolge_wartet_nicht_auf_spiegelfolge() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(64);
        let laeuft_durch = |state: &Arc<AppState>, frist: std::time::Duration| {
            let (tx, rx) = std::sync::mpsc::channel();
            let s = Arc::clone(state);
            std::thread::spawn(move || {
                tempo_tick(&s);
                let _ = tx.send(());
            });
            rx.recv_timeout(frist).is_ok()
        };
        let folge = state.audio_spiegel_sperre();
        assert!(
            laeuft_durch(&state, std::time::Duration::from_secs(5)),
            "ohne Deckfolge wartet der Wächter auf die Spiegelfolge"
        );
        state.effektfolgen.merke(vec![Stand::gebaut(
            Folge {
                ziel: EffektZiel::Deck {
                    deck: crate::deck::DeckId::A,
                },
                effekte: vec![echo("fx:deck")],
            },
            1,
            0,
            Arc::default(),
            120.0,
        )]);
        let (tx, rx) = std::sync::mpsc::channel();
        let s = Arc::clone(&state);
        std::thread::spawn(move || {
            tempo_tick(&s);
            let _ = tx.send(());
        });
        assert!(
            rx.recv_timeout(std::time::Duration::from_millis(200))
                .is_err(),
            "Kontrolle: mit Deckfolge wartet der Wächter auf die Folge"
        );
        drop(folge);
        assert!(
            rx.recv_timeout(std::time::Duration::from_secs(5)).is_ok(),
            "nach der Freigabe kommt er zurück"
        );
    }

    /// Ein Wert baut nichts um — über den Draht und über die Tat. Eine Folge aus einem umgangenen und einem
    /// klingenden Echo: Der Live-Wert der Dämpfung trifft Platz 0 unter den gebauten (Platz 1 der Folge), trägt die
    /// Baurevision und wird gespiegelt, ohne die Drahtrevision zu zählen. Absagen für fremde Parameter, Werte
    /// ausserhalb, veraltete Revisionen und zu lange Echos legen nichts in den Ring.
    #[test]
    fn wert_per_draht_und_per_tat_ohne_umbau() {
        use super::super::protocol::ErrorCode;
        use super::super::ws::tests::{naechster_audiobefehl as naechster, zustand_mit_ring};
        let (state, mut ring) = zustand_mit_ring(64);
        let stream = state.audio().as_ref().unwrap().stream_generation();
        let ziel = EffektZiel::Deck {
            deck: crate::deck::DeckId::A,
        };
        let mut umgangen = echo("fx:umgangen");
        umgangen.bypassed = true;
        uebernehme(
            &state,
            Wunsch {
                ziel,
                erwartet: 0,
                stream,
                tat: Tat::FolgeErsetzen {
                    effekte: vec![umgangen, echo("fx:a")],
                },
            },
        )
        .unwrap();
        assert!(matches!(
            naechster(&mut ring),
            Some(AudioBefehl::EffektfolgeSetzen(..))
        ));
        live_wert(&state, ziel, "fx:a", "damping", 0.8, Some(1), None).unwrap();
        match naechster(&mut ring) {
            Some(AudioBefehl::EffektParam {
                revision: 1,
                index: 0,
                kennung: 3,
                wert,
                gleiten: true,
                ..
            }) => assert_eq!(wert, 0.8),
            anders => panic!("erwartet ein Wert an Platz 0: {anders:?}"),
        }
        assert_eq!(state.effektfolgen.effekte(ziel)[1].damping, 0.8);
        assert_eq!(
            state.effektfolgen.bericht(ziel, Some(stream))["revision"],
            1
        );
        for (param, wert) in [
            ("cutoffHz", 900.0),
            ("mix", 1.5),
            ("beats", 8.0),
            ("fremd", 0.5),
        ] {
            let absage = live_wert(&state, ziel, "fx:a", param, wert, None, None).unwrap_err();
            assert!(
                matches!(absage.0, ErrorCode::BadRequest),
                "{param}: {absage:?}"
            );
        }
        let absage = live_wert(&state, ziel, "fx:a", "mix", 0.5, Some(7), None).unwrap_err();
        assert!(matches!(absage.0, ErrorCode::Verworfen), "{absage:?}");
        // Ein nicht gebauter Effekt: nur gespiegelt.
        live_wert(&state, ziel, "fx:umgangen", "damping", 0.1, None, None).unwrap();
        assert!(
            naechster(&mut ring).is_none(),
            "Absagen und Spiegel senden nichts"
        );
        let mut gesetzt = echo("fx:a");
        gesetzt.damping = 0.8;
        let setzen = |erwartet, effekt: &Effect| Wunsch {
            ziel,
            erwartet,
            stream,
            tat: Tat::EffektSetzen {
                effekt: effekt.clone(),
            },
        };
        uebernehme(&state, setzen(1, &gesetzt)).unwrap();
        assert!(naechster(&mut ring).is_none(), "gleiche Werte: nichts");
        gesetzt.mix = 0.3;
        uebernehme(&state, setzen(2, &gesetzt)).unwrap();
        assert!(matches!(
            naechster(&mut ring),
            Some(AudioBefehl::EffektParam {
                revision: 1,
                index: 0,
                kennung: 0,
                gleiten: false,
                ..
            })
        ));
        assert_eq!(
            state.effektfolgen.bericht(ziel, Some(stream))["revision"],
            3
        );
        gesetzt.mix = 0.0;
        assert_eq!(
            uebernehme(&state, setzen(3, &gesetzt)).unwrap_err().0,
            StatusCode::CONFLICT,
            "Kontrolle: ein Umbau wartet auf die Quittung des ersten"
        );
        alles_quittiert(&state.effektfolgen);
        uebernehme(&state, setzen(3, &gesetzt)).unwrap();
        assert!(matches!(
            naechster(&mut ring),
            Some(AudioBefehl::EffektfolgeSetzen(..))
        ));
    }
}
