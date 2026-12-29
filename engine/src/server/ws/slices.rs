use std::path::PathBuf;
use std::sync::Arc;

use crate::audio::{SampleAusschnitt, Stimme};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::decode::{GeteilterTrack, SamplerQuelle, TrackPuffer};
use crate::ressourcen::{Jobklasse, RessourcenLeihe};
use crate::server::AppState;
use crate::server::state::{SeqClipRueckweg, SeqClipRueckwegClip};

use super::{ERLAUBTE_ENDUNGEN, ErrorCode, Event, endung_erlaubt, fehler, pfad_erlaubt};

/// Vollständig vorbereitet; hält seinen Originalratenpuffer als Brokerressource.
/// Der Aufrufer kann mehrere Pads vorbereiten und danach einen atomaren Befehlsstapel senden.
pub(super) struct VorbereiteterSlice {
    name: String,
    pfad: PathBuf,
    spiegel: GeteilterTrack,
    callback: GeteilterTrack,
    leihe: RessourcenLeihe<SamplerQuelle>,
    ausschnitt: Option<SampleAusschnitt>,
}

impl VorbereiteterSlice {
    pub(super) fn original(
        name: String,
        pfad: PathBuf,
        spiegel: GeteilterTrack,
        callback: GeteilterTrack,
        leihe: RessourcenLeihe<SamplerQuelle>,
    ) -> Self {
        Self {
            name,
            pfad,
            spiegel,
            callback,
            leihe,
            ausschnitt: None,
        }
    }

    /// Dieselbe Aufnahme, aufbereitet für ein Gerät, das sie liest: Schnipsel an `grenzen`, dazu auf Wunsch die
    /// zerlegte Stimme auf ihrem eigenen Faden. Rechenarbeit; auf einem Blocking-Faden rufen.
    pub(super) fn mit_schnipseln(
        mut self,
        grenzen: &[u32],
        rate: u32,
        stimme: bool,
    ) -> Result<Self, String> {
        let track =
            crate::audio::geraete::kokytos_gut::mit_gut(&self.callback, grenzen, rate as f32)?;
        if stimme && let Some(gut) = track.schnipselgut() {
            crate::audio::geraete::kokytos_gut::wuensche_stimme(gut);
        }
        self.spiegel = Arc::clone(&track);
        self.callback = track;
        Ok(self)
    }

    pub(super) fn befehl(&self, adresse: Seqadresse, ziel: Stimme) -> AudioBefehl {
        SeqBefehl::Clip(ziel, Some(Arc::clone(&self.callback))).an(adresse)
    }

    /// Erst nach erfolgreichem Senden, innerhalb der Audio-Spiegelfolge.
    pub(super) fn in_spiegel(self, state: &AppState, adresse: Seqadresse, ziel: Stimme) {
        state.seq(adresse).setze_seq_clip_mit_ausschnitt(
            ziel,
            Some((self.name, self.pfad, self.spiegel, self.leihe)),
            self.ausschnitt,
        );
    }
}

/// Zu welcher Clipwahl ein Ladeauftrag gehört. Der Ressourcenbroker lässt je Bereich nur die jüngste Absicht gelten, und
/// jeder Auftrag stellt zwei: Datei prüfen, dann ihr PCM lesen. Der Folger lädt zur selben Wahl mehrmals nach und zählt
/// darum in einem eigenen Bereich; sonst gälte jedes Nachladen nach dem ersten als überholt.
#[derive(Clone, Copy)]
pub(super) struct Clipauftrag {
    generation: u64,
    /// Fortlaufende Nummer eines Nachladens; `None`: Die Wahl selbst lädt.
    nachgeladen: Option<u64>,
}

impl From<u64> for Clipauftrag {
    fn from(generation: u64) -> Self {
        Self {
            generation,
            nachgeladen: None,
        }
    }
}

impl Clipauftrag {
    pub(super) fn nachladen(generation: u64, nummer: u64) -> Self {
        Self {
            generation,
            nachgeladen: Some(nummer),
        }
    }

    pub(super) fn generation(self) -> u64 {
        self.generation
    }

    /// `stufe` 1 prüft die Datei, 2 liest ihr PCM.
    pub(super) fn absicht(
        self,
        adresse: Seqadresse,
        ziel: Stimme,
        stufe: u64,
    ) -> crate::ressourcen::Absicht {
        let (was, nummer) = match self.nachgeladen {
            None => ("clip", self.generation),
            Some(nummer) => ("nachladen", nummer),
        };
        crate::ressourcen::Absicht {
            bereich: format!("seq:{}:{was}:{}", adresse.index(), ziel.index()),
            generation: nummer.saturating_mul(4).saturating_add(stufe).max(1),
        }
    }
}

/// Kleiner Fehlerwert für Decoderjobs; erst am WebSocket-Rand wird das Ereignis gebaut.
#[derive(Debug)]
pub(super) struct VorbereitungsFehler {
    id: u32,
    code: ErrorCode,
    message: String,
    /// Der Broker hat den Auftrag abgelehnt oder abgebrochen; über die Datei sagt das nichts.
    am_broker: bool,
}

impl VorbereitungsFehler {
    /// Liegt es an der Datei oder an ihrem Fenster? Dann schweigt nur ihre Spur; alles andere betrifft das Laden.
    pub(super) fn liegt_an_der_datei(&self) -> bool {
        !self.am_broker && matches!(self.code, ErrorCode::LadeFehler | ErrorCode::BadRequest)
    }

    pub(super) fn aus_dem_broker(mut self, e: &crate::ressourcen::broker::Brokerfehler) -> Self {
        use crate::ressourcen::broker::Brokerfehler;
        self.am_broker = !matches!(e, Brokerfehler::Arbeit(_) | Brokerfehler::QuelleBelegt);
        self
    }

    pub(super) fn satz(&self) -> &str {
        &self.message
    }

    pub(super) fn ereignis(self) -> Event {
        fehler(self.id, self.code, self.message)
    }
}

pub(super) fn vorbereitungsfehler(
    id: u32,
    code: ErrorCode,
    message: String,
) -> VorbereitungsFehler {
    VorbereitungsFehler {
        id,
        code,
        message,
        am_broker: false,
    }
}

/// Warum eine Datei als Sample zu lang ist, oder `None`. Wie viele Sekunden passen, hängt an ihrer Rate und ihren Kanälen. Bevor
/// für eine Datei aus dem Explorer eine Spur entsteht, rechnet und sagt die Seite dasselbe.
pub(super) fn zu_lang(frames: u64, kanaele: u16, abtastrate: u32) -> Option<String> {
    let werte = (crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX / size_of::<f32>()) as u64;
    let hoechstens = werte / u64::from(kanaele.max(1));
    (frames > hoechstens).then(|| {
        format!(
            "Zu lang für eine Spur, höchstens {} Sekunden. Kokytos nimmt sie.",
            hoechstens / u64::from(abtastrate.max(1))
        )
    })
}

/// Länge des stummen Ersatzes in Frames.
const STILLE_FRAMES: usize = 64;

/// Ob dieser Clip der stumme Ersatz für eine fehlende Datei ist.
pub(super) fn ist_stiller_ersatz(clip: &TrackPuffer) -> bool {
    clip.frames() == STILLE_FRAMES && (0..STILLE_FRAMES).all(|i| clip.frame(i) == (0.0, 0.0))
}

/// Ein stummer Clip an der Stelle einer Datei, die fehlt oder nicht zu lesen ist. Die Stimme behält damit ein Sample und
/// spielt nicht ihren gebauten Klang; ohne Clip schlüge dort eine Kick oder Rauschen an. Und der Spiegel nennt weiter Datei
/// und Fenster des Projekts: Wer den Klang danach sichert, schreibt die Zuordnung zurück, statt sie zu löschen.
pub(super) async fn stiller_ersatz(
    state: &Arc<AppState>,
    id: u32,
    pfad: &str,
    ausschnitt: Option<SampleAusschnitt>,
) -> Result<VorbereiteterSlice, VorbereitungsFehler> {
    let Some(rate) = state.audio().as_ref().map(|a| a.abtastrate) else {
        return Err(vorbereitungsfehler(
            id,
            ErrorCode::KeinAudio,
            "Audio-Ausgabe läuft nicht".into(),
        ));
    };
    let schluessel = super::super::sampler_broker::source_key(
        crate::ressourcen::Quellschluessel {
            algorithmus: "hades-stiller-ersatz".into(),
            fingerprint: "stille-v1".into(),
            decoder_revision: 1,
        },
        0,
        rate,
    );
    let leihe = super::super::sampler_broker::quelle(
        state.ressourcen(),
        Jobklasse::HoerbaresVorladen,
        schluessel,
        None,
        rate,
        super::super::sampler_broker::Quellreserve {
            original_pcm_max: (STILLE_FRAMES * size_of::<f32>()) as u64,
            decoder_arbeit_max: 0,
        },
        move |_| {
            Ok(TrackPuffer::aus_samples(
                vec![0.0; STILLE_FRAMES].into_boxed_slice(),
                1,
                rate,
                STILLE_FRAMES,
            ))
        },
    )
    .await
    .map_err(|e| {
        vorbereitungsfehler(id, ErrorCode::LadeFehler, e.to_string()).aus_dem_broker(&e)
    })?;
    let pfad = PathBuf::from(pfad);
    let name = pfad
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    let spiegel = TrackPuffer::aus_sampler_leihe(leihe.clone());
    Ok(VorbereiteterSlice {
        name,
        pfad,
        callback: Arc::clone(&spiegel),
        spiegel,
        leihe,
        ausschnitt,
    })
}

/// Ein Clip darf nur einen tatsächlich aktivierten Sampler erreichen.
pub(super) fn pruefe_ziel(state: &AppState, adresse: Seqadresse) -> Result<(), String> {
    if let Seqadresse::Deck(deck) = adresse {
        if deck.index() >= state.aktive_kanaele() {
            return Err(format!(
                "Deck {} ist kein aktiver Kanal",
                deck.kurz().to_uppercase()
            ));
        }
        if state.deck_inhalt(deck) != crate::server::protocol::Deckinhalt::Sequenzer {
            return Err(format!(
                "Deck {} zuerst auf Sequenzer umschalten",
                deck.kurz().to_uppercase()
            ));
        }
    }
    Ok(())
}

/// Die UI kann ihre bestaetigte Anzeigequelle zusammen mit dem Framefenster binden.
pub(super) struct SliceWahl {
    pub ausschnitt: SampleAusschnitt,
    pub quellen_fassung: Option<String>,
}
impl From<SampleAusschnitt> for SliceWahl {
    fn from(ausschnitt: SampleAusschnitt) -> Self {
        Self {
            ausschnitt,
            quellen_fassung: None,
        }
    }
}

struct ClipStapelEintrag {
    stimme: Stimme,
    pfad: String,
    wahl: SliceWahl,
    generation: u64,
}

pub(super) struct ClipStapelAbsicht {
    adresse: Seqadresse,
    stimmenzahl: u8,
    nur_leer: bool,
    rueckweg: Option<(String, Vec<SeqClipRueckwegClip>)>,
    clips: Vec<ClipStapelEintrag>,
}

/// Einzelclip und Stapel teilen dasselbe Gate wie die abschliessende
/// Stapelpruefung: Eine spaetere Absicht kann dadurch erst nach dem Publish gewinnen.
pub(super) fn clip_absicht(state: &AppState, adresse: Seqadresse, stimme: Stimme) -> u64 {
    state.in_audio_spiegel_folge(|| state.seq(adresse).neue_seq_clip_generation(stimme))
}

/// Validiert Ziele und registriert alle Padgenerationen beim Empfang des Befehls.
pub(super) fn clip_stapel_absicht(
    state: &AppState,
    id: u32,
    adresse: Seqadresse,
    clips: Vec<crate::server::protocol::SeqClipStapelEintrag>,
    nur_leer: bool,
    rueckweg_id: Option<String>,
) -> Result<ClipStapelAbsicht, VorbereitungsFehler> {
    state.in_audio_spiegel_folge(|| {
        if let Err(grund) = pruefe_ziel(state, adresse) {
            return Err(vorbereitungsfehler(id, ErrorCode::BadRequest, grund));
        }
        if clips.is_empty() || clips.len() > crate::audio::MAX_STIMMEN {
            return Err(vorbereitungsfehler(
                id,
                ErrorCode::BadRequest,
                format!(
                    "Ein Clipstapel braucht 1 bis {} unterschiedliche Stimmen",
                    crate::audio::MAX_STIMMEN
                ),
            ));
        }
        if rueckweg_id
            .as_deref()
            .is_some_and(|kennung| !gueltige_rueckweg_id(kennung))
        {
            return Err(vorbereitungsfehler(
                id,
                ErrorCode::BadRequest,
                "rueckwegId muss aus genau 32 hexadezimalen Zeichen bestehen".into(),
            ));
        }
        if rueckweg_id.as_deref().is_some_and(|kennung| {
            state
                .seq_clip_rueckweg()
                .is_some_and(|vorher| vorher.kennung == kennung)
        }) {
            return Err(vorbereitungsfehler(
                id,
                ErrorCode::BadRequest,
                "rueckwegId wurde bereits verwendet".into(),
            ));
        }
        let stimmenzahl = state.seq(adresse).seq_stimmen();
        let mut gesehen = [false; crate::audio::MAX_STIMMEN];
        let mut ungeprueft = Vec::with_capacity(clips.len());
        for clip in clips {
            let stimme: Stimme = clip.stimme.into();
            let index = stimme.index();
            if index >= usize::from(stimmenzahl) {
                return Err(vorbereitungsfehler(
                    id,
                    ErrorCode::BadRequest,
                    format!(
                        "Stimme {} ist nicht aktiv; der Sequenzer führt {stimmenzahl} Stimmen",
                        index + 1
                    ),
                ));
            }
            if gesehen[index] {
                return Err(vorbereitungsfehler(
                    id,
                    ErrorCode::BadRequest,
                    format!("Stimme {} steht mehrfach im Clipstapel", index + 1),
                ));
            }
            gesehen[index] = true;
            ungeprueft.push((
                stimme,
                clip.pfad,
                SliceWahl {
                    ausschnitt: clip.ausschnitt,
                    quellen_fassung: Some(clip.quellen_fassung),
                },
            ));
        }
        let seq = state.seq(adresse);
        if nur_leer {
            let belegt = seq.seq_clip_tracks();
            if let Some((stimme, _, _)) = ungeprueft
                .iter()
                .find(|(stimme, _, _)| belegt[stimme.index()].is_some())
            {
                return Err(vorbereitungsfehler(
                    id,
                    ErrorCode::Verworfen,
                    format!(
                        "Clipstapel nurLeer abgelehnt: Stimme {} ist bereits belegt",
                        stimme.index() + 1
                    ),
                ));
            }
        }
        let rueckweg = rueckweg_id.map(|kennung| {
            let vorher = ungeprueft
                .iter()
                .map(|(stimme, _, _)| seq.seq_clip_rueckweg_clip(*stimme))
                .collect();
            (kennung, vorher)
        });
        let clips = ungeprueft
            .into_iter()
            .map(|(stimme, pfad, wahl)| ClipStapelEintrag {
                stimme,
                pfad,
                wahl,
                generation: seq.neue_seq_clip_generation(stimme),
            })
            .collect();
        Ok(ClipStapelAbsicht {
            adresse,
            stimmenzahl,
            nur_leer,
            rueckweg,
            clips,
        })
    })
}

/// Bereitet alle Ausschnitte nacheinander vor und publiziert sie als eine Audio-Operation.
pub(super) async fn lade_clip_stapel(
    state: &Arc<AppState>,
    id: u32,
    absicht: ClipStapelAbsicht,
) -> Event {
    let adresse = absicht.adresse;
    let mut clips = Vec::with_capacity(absicht.clips.len());
    for eintrag in absicht.clips {
        if state.seq(adresse).seq_clip_generation(eintrag.stimme) != eintrag.generation {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Clipstapel wurde durch eine neuere Padwahl ersetzt".into(),
            );
        }
        match bereite_vor(
            state,
            id,
            adresse,
            eintrag.stimme,
            eintrag.pfad,
            eintrag.wahl,
            eintrag.generation,
        )
        .await
        {
            Ok(vorbereitet) => clips.push((eintrag.stimme, eintrag.generation, vorbereitet)),
            Err(fehler) => return fehler.ereignis(),
        }
    }
    let befehle = clips
        .iter()
        .map(|(stimme, _, vorbereitet)| vorbereitet.befehl(adresse, *stimme))
        .collect();
    state.in_audio_spiegel_folge(|| {
        if let Err(grund) = pruefe_ziel(state, adresse) {
            return fehler(id, ErrorCode::BadRequest, grund);
        }
        let seq = state.seq(adresse);
        if seq.seq_stimmen() != absicht.stimmenzahl
            || clips.iter().any(|(stimme, generation, _)| {
                seq.seq_clip_generation(*stimme) != *generation
                    || stimme.index() >= usize::from(absicht.stimmenzahl)
            })
        {
            return fehler(id, ErrorCode::Ueberlastet, "Clipstapel-Ziel oder Stimmenzahl wurde während der Vorbereitung geändert".into());
        }
        if absicht.nur_leer {
            let belegt = seq.seq_clip_tracks();
            if let Some((stimme, _, _)) = clips
                .iter()
                .find(|(stimme, _, _)| belegt[stimme.index()].is_some())
            {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    format!(
                        "Clipstapel nurLeer abgelehnt: Stimme {} wurde waehrend der Vorbereitung belegt",
                        stimme.index() + 1
                    ),
                );
            }
        }
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
        };
        if clips.iter().any(|(_, _, clip)| !clip.callback.sampler_passt_fuer_rate(audio.abtastrate)) {
            return fehler(id, ErrorCode::Ueberlastet, "Audiogerät wurde während der Clipstapel-Vorbereitung gewechselt; bitte erneut laden".into());
        }
        if !audio.sende_alle(befehle) {
            return fehler(id, ErrorCode::Ueberlastet, "Befehlspuffer voll; kein Ausschnitt des Clipstapels wurde übernommen".into());
        }
        let generationen: Vec<_> = clips
            .iter()
            .map(|(stimme, generation, _)| (*stimme, *generation))
            .collect();
        for (stimme, _, vorbereitet) in clips {
            vorbereitet.in_spiegel(state, adresse, stimme);
        }
        let rueckweg = absicht.rueckweg.map(|(kennung, mut vorher)| {
            for clip in &mut vorher {
                if let Some((_, generation)) = generationen
                    .iter()
                    .find(|(stimme, _)| *stimme == clip.stimme)
                {
                    clip.nach_generation = *generation;
                }
            }
            SeqClipRueckweg {
                adresse,
                kennung,
                abtastrate: audio.abtastrate,
                clips: vorher,
            }
        });
        let alt = state.setze_seq_clip_rueckweg(rueckweg);
        drop(alt);
        Event::Ok { id }
    })
}

fn gueltige_rueckweg_id(kennung: &str) -> bool {
    kennung.len() == 32 && kennung.bytes().all(|b| b.is_ascii_hexdigit())
}

pub(super) fn clip_stapel_zurueck(
    state: &AppState,
    id: u32,
    adresse: Seqadresse,
    kennung: &str,
) -> Event {
    state.in_audio_spiegel_folge(|| {
        if !gueltige_rueckweg_id(kennung) {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "rueckwegId muss aus genau 32 hexadezimalen Zeichen bestehen".into(),
            );
        }
        let Some(rueckweg) = state.seq_clip_rueckweg() else {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Dieser Sample-Rueckweg ist nicht mehr verfuegbar".into(),
            );
        };
        if rueckweg.kennung != kennung || rueckweg.adresse != adresse {
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Sample-Rueckweg gehoert zu einer anderen Uebernahme oder Sequenzer-Adresse".into(),
            );
        }
        if let Err(grund) = pruefe_ziel(state, adresse) {
            return fehler(id, ErrorCode::Verworfen, grund);
        }
        let seq = state.seq(adresse);
        if rueckweg.clips.iter().any(|clip| {
            clip.stimme.index() >= usize::from(seq.seq_stimmen())
                || seq.seq_clip_generation(clip.stimme) != clip.nach_generation
        }) {
            let abgelaufen = state.nimm_seq_clip_rueckweg(kennung);
            drop(abgelaufen);
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Sample-Rueckweg abgelehnt: Padwahl oder aktive Stimmen wurden inzwischen geaendert".into(),
            );
        }
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe laeuft nicht".into());
        };
        if audio.abtastrate != rueckweg.abtastrate {
            let abgelaufen = state.nimm_seq_clip_rueckweg(kennung);
            drop(abgelaufen);
            return fehler(
                id,
                ErrorCode::Verworfen,
                "Sample-Rueckweg abgelehnt: Das Audiogeraet hat eine andere Abtastrate".into(),
            );
        }
        let mut befehle = Vec::with_capacity(rueckweg.clips.len());
        let mut wiederherstellungen = Vec::with_capacity(rueckweg.clips.len());
        for clip in &rueckweg.clips {
            if let Some(track) = &clip.track
                && !track.sampler_passt_fuer_rate(audio.abtastrate)
            {
                return fehler(
                    id,
                    ErrorCode::Verworfen,
                    "Sample-Rueckweg abgelehnt: Ein Clip passt nicht mehr zur Audiogeraet-Rate".into(),
                );
            }
            let eintrag = match (&clip.name, &clip.pfad, &clip.track, &clip.leihe) {
                (Some(name), Some(pfad), Some(track), Some(leihe)) => Some((
                    name.clone(),
                    pfad.clone(),
                    Arc::clone(track),
                    leihe.clone(),
                )),
                (None, None, None, None) if clip.ausschnitt.is_none() => None,
                _ => {
                    return fehler(
                        id,
                        ErrorCode::Verworfen,
                        "Sample-Rueckweg abgelehnt: Der gespeicherte Clip-Spiegel ist inkonsistent".into(),
                    );
                }
            };
            let callback = eintrag.as_ref().map(|(_, _, track, _)| Arc::clone(track));
            befehle.push(SeqBefehl::Clip(clip.stimme, callback).an(adresse));
            wiederherstellungen.push((clip.stimme, eintrag, clip.ausschnitt));
        }
        if !audio.sende_alle(befehle) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll; der Sample-Rueckweg kann erneut versucht werden".into(),
            );
        }
        for (stimme, eintrag, ausschnitt) in wiederherstellungen {
            seq.setze_seq_clip_mit_ausschnitt(stimme, eintrag, ausschnitt);
            seq.neue_seq_clip_generation(stimme);
        }
        let verbraucht = state.nimm_seq_clip_rueckweg(kennung);
        drop(verbraucht);
        Event::Ok { id }
    })
}

pub(super) async fn bereite_vor(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    ziel: Stimme,
    pfad: String,
    wahl: impl Into<SliceWahl>,
    auftrag: impl Into<Clipauftrag>,
) -> Result<VorbereiteterSlice, VorbereitungsFehler> {
    let SliceWahl {
        ausschnitt,
        quellen_fassung,
    } = wahl.into();
    let auftrag: Clipauftrag = auftrag.into();
    let generation = auftrag.generation();
    pruefe_ziel(state, adresse)
        .map_err(|grund| vorbereitungsfehler(id, ErrorCode::BadRequest, grund))?;
    if !state.hat_audio() {
        return Err(vorbereitungsfehler(
            id,
            ErrorCode::KeinAudio,
            "Audio-Ausgabe läuft nicht".into(),
        ));
    }
    let pfad = PathBuf::from(pfad);
    if !endung_erlaubt(&pfad) {
        return Err(vorbereitungsfehler(
            id,
            ErrorCode::BadRequest,
            format!(
                "Dateiendung nicht unterstützt. Erlaubt sind: {}",
                ERLAUBTE_ENDUNGEN.join(", ")
            ),
        ));
    }
    let pfad = pfad_erlaubt(&pfad, state)
        .map_err(|grund| vorbereitungsfehler(id, ErrorCode::BadRequest, grund))?;
    let abbruch_state = Arc::clone(state);
    let quelle = super::super::deck_stream::quelle_gehalten_erwartet_anfordern(
        state,
        pfad.clone(),
        Jobklasse::HoerbaresVorladen,
        Some(auftrag.absicht(adresse, ziel, 1)),
        quellen_fassung.as_deref(),
        move || abbruch_state.seq(adresse).seq_clip_generation(ziel) != generation,
    )
    .await
    .map(|(quelle, anker)| quelle.mit_anker(anker))
    .map_err(|e| {
        use super::super::wellen::QuellenauftragFehler;
        match &e {
            QuellenauftragFehler::Fassung => {
                vorbereitungsfehler(id, ErrorCode::Verworfen, e.to_string())
            }
            QuellenauftragFehler::Broker(grund) => {
                vorbereitungsfehler(id, ErrorCode::LadeFehler, e.to_string()).aus_dem_broker(grund)
            }
        }
    })?;
    ausschnitt
        .pruefe(quelle.info())
        .map_err(|grund| vorbereitungsfehler(id, ErrorCode::BadRequest, grund))?;
    let name = format!(
        "{} [{}..{}]",
        pfad.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default(),
        ausschnitt.anfang,
        ausschnitt.anfang + ausschnitt.laenge
    );
    let rate = state
        .audio()
        .as_ref()
        .map(|a| a.abtastrate)
        .ok_or_else(|| {
            vorbereitungsfehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into())
        })?;
    let schluessel = super::super::sampler_broker::source_key(
        quelle.schluessel().clone(),
        ausschnitt.parameter_digest(),
        rate,
    );
    let ergebnis_bytes = ausschnitt.laenge.checked_mul(8).ok_or_else(|| {
        vorbereitungsfehler(
            id,
            ErrorCode::BadRequest,
            "Sampler-Ausschnitt ist zu groß".into(),
        )
    })?;
    let anfrage = super::super::sampler_broker::quelle(
        state.ressourcen(),
        Jobklasse::HoerbaresVorladen,
        schluessel,
        Some(auftrag.absicht(adresse, ziel, 2)),
        rate,
        super::super::sampler_broker::Quellreserve {
            original_pcm_max: ergebnis_bytes,
            decoder_arbeit_max: crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES,
        },
        move |schein| ausschnitt.dekodiere(&quelle, &mut || schein.soll_abbrechen()),
    );
    let leihe = super::super::sampler_broker::warte_mit_abbruch(
        async { Ok::<_, String>(anfrage.await) },
        &|| state.seq(adresse).seq_clip_generation(ziel) != generation,
        "Clipwahl wurde durch eine neuere Absicht ersetzt",
    )
    .await
    .map_err(|e| vorbereitungsfehler(id, ErrorCode::Ueberlastet, e))?
    .map_err(|e| {
        vorbereitungsfehler(id, ErrorCode::LadeFehler, e.to_string()).aus_dem_broker(&e)
    })?;
    if state.seq(adresse).seq_clip_generation(ziel) != generation {
        return Err(vorbereitungsfehler(
            id,
            ErrorCode::Ueberlastet,
            "Clipwahl wurde durch eine neuere Absicht ersetzt".into(),
        ));
    }
    let spiegel = TrackPuffer::aus_sampler_leihe(leihe.clone());
    let callback = Arc::clone(&spiegel);
    Ok(VorbereiteterSlice {
        name,
        pfad,
        spiegel,
        callback,
        leihe,
        ausschnitt: Some(ausschnitt),
    })
}

/// Die Aufnahme eines Geräts, fertig zum Lesen: Datei oder Fenster wie bei jeder Samplespur, dazu ihre Schnipsel und
/// auf Wunsch die zerlegte Stimme. Der eine Weg für Klangladen und Folger.
pub(super) async fn bereite_aufnahme_vor(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    ziel: Stimme,
    aufnahme: &crate::projekt::geraete::material::Aufnahme,
    stimme: bool,
    auftrag: impl Into<Clipauftrag>,
) -> Result<VorbereiteterSlice, VorbereitungsFehler> {
    let auftrag: Clipauftrag = auftrag.into();
    let ort = aufnahme.ort.clone();
    let slice = match aufnahme.ausschnitt {
        Some(a) => bereite_vor(state, id, adresse, ziel, ort, a, auftrag).await?,
        None => super::bereite_original_clip_vor(state, id, adresse, ziel, ort, auftrag).await?,
    };
    let rate = state
        .audio()
        .as_ref()
        .map(|a| a.abtastrate)
        .ok_or_else(|| {
            vorbereitungsfehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into())
        })?;
    let grenzen = aufnahme.grenzen.clone();
    tokio::task::spawn_blocking(move || slice.mit_schnipseln(&grenzen, rate, stimme))
        .await
        .map_err(|e| vorbereitungsfehler(id, ErrorCode::LadeFehler, e.to_string()))?
        .map_err(|e| vorbereitungsfehler(id, ErrorCode::LadeFehler, e))
}

pub(super) async fn lade_clip(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    ziel: Stimme,
    pfad: String,
    wahl: impl Into<SliceWahl>,
    generation: u64,
) -> Event {
    let vorbereitet = match bereite_vor(state, id, adresse, ziel, pfad, wahl, generation).await {
        Ok(slice) => slice,
        Err(e) => return e.ereignis(),
    };
    uebernehme_clip(state, id, adresse, ziel, vorbereitet, generation)
}

pub(super) fn uebernehme_clip(
    state: &Arc<AppState>,
    id: u32,
    adresse: Seqadresse,
    ziel: Stimme,
    vorbereitet: VorbereiteterSlice,
    generation: u64,
) -> Event {
    state.in_audio_spiegel_folge(|| {
        if let Err(grund) = pruefe_ziel(state, adresse) {
            return fehler(id, ErrorCode::BadRequest, grund);
        }
        if state.seq(adresse).seq_clip_generation(ziel) != generation {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Clipwahl wurde durch eine neuere Absicht ersetzt".into(),
            );
        }
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
        };
        if !vorbereitet
            .callback
            .sampler_passt_fuer_rate(audio.abtastrate)
            || vorbereitet
                .callback
                .schnipselgut()
                .is_some_and(|g| !g.passt_zu(audio.abtastrate))
        {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Audiogerät wurde während der Clipvorbereitung gewechselt; bitte erneut laden"
                    .into(),
            );
        }
        if !audio.sende(vorbereitet.befehl(adresse, ziel)) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Ausschnitt nicht übernommen".into(),
            );
        }
        vorbereitet.in_spiegel(state, adresse, ziel);
        Event::Ok { id }
    })
}

/// Die Absicht wird beim Empfang registriert, nicht erst beim Start des Decoderjobs.
pub(super) struct MusterAbsicht {
    adresse: Seqadresse,
    generation: u64,
    clip_generationen: [u64; crate::audio::MAX_STIMMEN],
}

pub(super) fn muster_absicht(state: &AppState, adresse: Seqadresse) -> MusterAbsicht {
    state.in_audio_spiegel_folge(|| {
        let seq = state.seq(adresse);
        let generation = seq.neue_seq_muster_generation();
        let mut clip_generationen = [0; crate::audio::MAX_STIMMEN];
        for s in Stimme::alle_bis(crate::audio::MAX_STIMMEN) {
            clip_generationen[s.index()] = seq.neue_seq_clip_generation(s);
        }
        MusterAbsicht {
            adresse,
            generation,
            clip_generationen,
        }
    })
}

/// SeqLoad besitzt eine eigene letzte Absicht; mehrere Decoder dürfen keinen alten Musterstand publizieren.
pub(super) async fn lade_muster(
    state: &Arc<AppState>,
    id: u32,
    name: String,
    absicht: MusterAbsicht,
) -> Event {
    let vorbereitet = match crate::muster::bereite_laden_vor(&name, absicht.adresse) {
        Ok(m) => m,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    lade_muster_vorbereitet(state, id, vorbereitet, absicht).await
}

async fn lade_muster_vorbereitet(
    state: &Arc<AppState>,
    id: u32,
    mut muster: crate::muster::MusterVorbereitung,
    absicht: MusterAbsicht,
) -> Event {
    let adresse = absicht.adresse;
    let generation = absicht.generation;
    if let Err(grund) = pruefe_ziel(state, adresse) {
        return fehler(id, ErrorCode::BadRequest, grund);
    }
    // Die Spuren des Musters zählen zur Gesamtgrenze aller Sequenzer.
    if let Err(grund) = state.pruefe_spuren_gesamt(adresse, usize::from(muster.stimmen())) {
        return fehler(id, ErrorCode::BadRequest, grund);
    }
    if state.seq(adresse).seq_muster_generation() != generation {
        return fehler(
            id,
            ErrorCode::Ueberlastet,
            "Musterwahl wurde durch eine neuere Absicht ersetzt".into(),
        );
    }
    if !state.hat_audio() {
        return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
    }
    // Der Empfang hat bereits alle 16 Padgenerationen angemeldet.
    let quellen = core::mem::take(&mut muster.clip_quellen);
    let absichten: Vec<_> = quellen
        .into_iter()
        .map(|q| {
            let n = absicht.clip_generationen[q.stimme.index()];
            (q, n)
        })
        .collect();
    let mut clips = Vec::with_capacity(absichten.len());
    for (quelle, clip_generation) in absichten {
        if state.seq(adresse).seq_muster_generation() != generation {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Musterwahl wurde durch eine neuere Absicht ersetzt".into(),
            );
        }
        let vorbereitet = match (quelle.pfad, quelle.ausschnitt) {
            (None, None) => None,
            (Some(pfad), None) if pfad.is_empty() => None,
            (Some(pfad), None) => match super::bereite_original_clip_vor(
                state,
                id,
                adresse,
                quelle.stimme,
                pfad,
                clip_generation,
            )
            .await
            {
                Ok(c) => Some(c),
                Err(e) => return e.ereignis(),
            },
            (Some(pfad), Some(ausschnitt)) => match bereite_vor(
                state,
                id,
                adresse,
                quelle.stimme,
                pfad,
                ausschnitt,
                clip_generation,
            )
            .await
            {
                Ok(c) => Some(c),
                Err(e) => return e.ereignis(),
            },
            (None, Some(_)) => {
                return fehler(
                    id,
                    ErrorCode::BadRequest,
                    "Ein Ausschnitt hat keine Originalquelle".into(),
                );
            }
        };
        clips.push((quelle.stimme, clip_generation, vorbereitet));
    }
    let mut befehle = muster.nimm_befehle();
    for (stimme, _, clip) in &clips {
        befehle.push(clip.as_ref().map_or_else(
            || SeqBefehl::Clip(*stimme, None).an(adresse),
            |c| c.befehl(adresse, *stimme),
        ));
    }
    state.in_audio_spiegel_folge(|| {
        if let Err(grund) = pruefe_ziel(state, adresse) {
            return fehler(id, ErrorCode::BadRequest, grund);
        }
        if state.seq(adresse).seq_muster_generation() != generation
            || Stimme::alle_bis(crate::audio::MAX_STIMMEN).any(|s| {
                state.seq(adresse).seq_clip_generation(s) != absicht.clip_generationen[s.index()]
            })
        {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Muster- oder Padwahl wurde durch eine neuere Absicht ersetzt".into(),
            );
        }
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
        };
        if clips.iter().any(|(_, _, c)| {
            c.as_ref()
                .is_some_and(|c| !c.callback.sampler_passt_fuer_rate(audio.abtastrate))
        }) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Audiogerät wurde während der Mustervorbereitung gewechselt; bitte erneut laden"
                    .into(),
            );
        }
        if !audio.sende_alle(befehle) {
            return fehler(
                id,
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Muster und Pads bleiben unverändert".into(),
            );
        }
        muster.spiegeln(state);
        for (stimme, _, clip) in clips {
            match clip {
                Some(c) => c.in_spiegel(state, adresse, stimme),
                None => state.seq(adresse).setze_seq_clip(stimme, None),
            }
        }
        Event::Ok { id }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// 12 MiB sind bei zwei Kanälen 1 572 864 Frames, bei einem doppelt so viele. Der Satz nennt, was die Datei selbst dürfte.
    #[test]
    fn eine_zu_lange_datei_erfaehrt_wie_lang_sie_sein_darf() {
        let satz = |sekunden: u32| {
            Some(format!(
                "Zu lang für eine Spur, höchstens {sekunden} Sekunden. Kokytos nimmt sie."
            ))
        };
        assert_eq!(zu_lang(1_572_864, 2, 44_100), None);
        assert_eq!(zu_lang(1_572_865, 2, 44_100), satz(35));
        assert_eq!(zu_lang(1_572_865, 2, 48_000), satz(32));
        assert_eq!(zu_lang(3_145_728, 1, 44_100), None);
        assert_eq!(zu_lang(3_145_729, 1, 44_100), satz(71));
        assert_eq!(zu_lang(0, 0, 0), None, "der Kopf nennt keine Länge");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn padquelle_bestaetigt_a_verwirft_ersatz_b_und_liest_b_erst_nach_neuer_pruefung() {
        let ordner = crate::testordner::Testordner::neu("pad-quellenfassung");
        let pfad = ordner.join("quelle.wav");
        let b = ordner.join("ersatz.wav");
        let schreibe = |p: &std::path::Path, paar: [f32; 2]| {
            let mut w = crate::aufnahme::WavSchreiber::neu_mit_bits(p, 48_000, 2, 32).unwrap();
            w.schreibe(
                &std::iter::repeat_n(paar, 4000)
                    .flatten()
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            w.sichere().unwrap();
        };
        schreibe(&pfad, [0.125, -0.0625]);
        schreibe(&b, [0.375, -0.25]);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(128);
        state.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Global;
        let ziel = Stimme::Kick;
        let ausschnitt = SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 97,
            laenge: 1000,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: Kurve::Linear,
            ausblend_kurve: Kurve::Linear,
        };
        let anzeigen = |p: PathBuf| {
            let state = Arc::clone(&state);
            async move {
                super::super::super::wellen::samplefenster(
                    state.ressourcen(),
                    p,
                    None,
                    97,
                    1000,
                    None,
                )
                .await
                .unwrap()
                .quellenfassung()
                .to_string()
            }
        };
        let fassung_a = anzeigen(pfad.clone()).await;
        let generation = state.seq(adresse).neue_seq_clip_generation(ziel);
        let ok = lade_clip(
            &state,
            701,
            adresse,
            ziel,
            pfad.to_string_lossy().into_owned(),
            SliceWahl {
                ausschnitt,
                quellen_fassung: Some(fassung_a.clone()),
            },
            generation,
        )
        .await;
        assert!(matches!(ok, Event::Ok { id: 701 }));
        let gehalten_a = state.seq(adresse).seq_clip_tracks()[ziel.index()]
            .clone()
            .unwrap();
        assert_eq!(gehalten_a.frame(400), (0.125, -0.0625));
        let mut echte_a = false;
        while let Ok(befehl) = ring.pop() {
            if let AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Clip(stimme, Some(pcm))) = befehl
            {
                assert_eq!(stimme, ziel);
                assert!(Arc::ptr_eq(&pcm, &gehalten_a));
                echte_a = true;
            }
        }
        assert!(
            echte_a,
            "positiver Fall sendet den echten vorbereiteten Puffer"
        );
        std::fs::rename(&b, &pfad).unwrap();
        let generation = state.seq(adresse).neue_seq_clip_generation(ziel);
        let worker_vor = state.ressourcen().bilanz().worker_gestartet;
        let verworfen = lade_clip(
            &state,
            702,
            adresse,
            ziel,
            pfad.to_string_lossy().into_owned(),
            SliceWahl {
                ausschnitt,
                quellen_fassung: Some(fassung_a),
            },
            generation,
        )
        .await;
        assert!(matches!(
            verworfen,
            Event::Error {
                id: Some(702),
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        assert_eq!(
            state.ressourcen().bilanz().worker_gestartet,
            worker_vor + 1,
            "nur budgetierte Quellenhaltung; kein Decoder- oder PCMauftrag bei Mismatch"
        );
        assert!(ring.pop().is_err());
        assert!(Arc::ptr_eq(
            &gehalten_a,
            state.seq(adresse).seq_clip_tracks()[ziel.index()]
                .as_ref()
                .unwrap()
        ));
        let fassung_b = anzeigen(pfad.clone()).await;
        let generation = state.seq(adresse).neue_seq_clip_generation(ziel);
        let ok = lade_clip(
            &state,
            703,
            adresse,
            ziel,
            pfad.to_string_lossy().into_owned(),
            SliceWahl {
                ausschnitt,
                quellen_fassung: Some(fassung_b),
            },
            generation,
        )
        .await;
        assert!(matches!(ok, Event::Ok { id: 703 }));
        assert_eq!(
            state.seq(adresse).seq_clip_tracks()[ziel.index()]
                .as_ref()
                .unwrap()
                .frame(400),
            (0.375, -0.25)
        );
        while ring.pop().is_ok() {}
        let generation = state.seq(adresse).neue_seq_clip_generation(ziel);
        assert!(
            matches!(
                lade_clip(
                    &state,
                    704,
                    adresse,
                    ziel,
                    pfad.to_string_lossy().into_owned(),
                    ausschnitt,
                    generation
                )
                .await,
                Event::Ok { id: 704 }
            ),
            "fehlende Erwartung bleibt kompatibler frischer Pfadweg"
        );
    }

    use crate::schnitt::Kurve;

    fn stapel_clip(stimme: usize, pfad: &str) -> crate::server::protocol::SeqClipStapelEintrag {
        let quellen_fassung = if std::path::Path::new(pfad).exists() {
            let fassung =
                crate::ressourcen::dateifassung::Dateifassung::lesen(std::path::Path::new(pfad))
                    .unwrap();
            let schluessel = fassung
                .quellschluessel(crate::server::wellen::WELLEN_DECODER_REVISION)
                .unwrap();
            format!(
                "{}:{}:{}",
                schluessel.algorithmus, schluessel.decoder_revision, schluessel.fingerprint
            )
        } else {
            "sha256:testquelle".to_string()
        };
        serde_json::from_value(serde_json::json!({
            "stimme": match stimme {
                0 => serde_json::json!("kick"),
                1 => serde_json::json!("snare"),
                2 => serde_json::json!("hihat"),
                3 => serde_json::json!("bass"),
                n => serde_json::json!(n),
            },
            "pfad": pfad,
            "quellenFassung": quellen_fassung,
            "ausschnitt": {
                "abtastrate": 48000, "anfang": 0, "laenge": 1000,
                "einblendFrames": 0, "ausblendFrames": 0,
                "einblendKurve": "linear", "ausblendKurve": "linear"
            }
        }))
        .unwrap()
    }

    #[test]
    fn clipstapel_prueft_doppelte_inaktive_und_maximal_sechzehn_ziele_vor_absicht() {
        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        let seq = state.seq(Seqadresse::Global);
        let kick = Stimme::Kick;
        let snare = Stimme::Snare;
        let gen_kick = seq.seq_clip_generation(kick);
        let duplicate = clip_stapel_absicht(
            &state,
            801,
            Seqadresse::Global,
            vec![stapel_clip(0, "a.wav"), stapel_clip(0, "b.wav")],
            false,
            None,
        );
        assert!(matches!(
            duplicate.map_err(VorbereitungsFehler::ereignis),
            Err(Event::Error { .. })
        ));
        assert_eq!(
            seq.seq_clip_generation(kick),
            gen_kick,
            "ungueltige Ziele reservieren keine Absicht"
        );

        seq.setze_seq_stimmen(2);
        let inactive = clip_stapel_absicht(
            &state,
            802,
            Seqadresse::Global,
            vec![stapel_clip(0, "a.wav"), stapel_clip(2, "b.wav")],
            false,
            None,
        );
        assert!(matches!(
            inactive.map_err(VorbereitungsFehler::ereignis),
            Err(Event::Error { .. })
        ));
        assert_eq!(seq.seq_clip_generation(kick), gen_kick);
        assert_eq!(seq.seq_clip_generation(snare), 0);

        seq.setze_seq_stimmen(crate::audio::MAX_STIMMEN as u8);
        let alle = (0..crate::audio::MAX_STIMMEN)
            .map(|i| stapel_clip(i, "stapel.wav"))
            .collect();
        let absicht =
            clip_stapel_absicht(&state, 803, Seqadresse::Global, alle, false, None).unwrap();
        assert_eq!(absicht.clips.len(), crate::audio::MAX_STIMMEN);
        assert_eq!(absicht.stimmenzahl, crate::audio::MAX_STIMMEN as u8);
        assert!(ring.pop().is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clipstapel_nur_leer_lehnt_belegtes_ziel_vor_jeder_generation_ab() {
        let ordner = crate::testordner::Testordner::neu("slice-stapel-nur-leer");
        let pfad = ordner.join("belegt.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&vec![0.25; 2_000]).unwrap();
        writer.sichere().unwrap();
        drop(writer);

        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Global;
        let belegt = Stimme::Kick;
        let ausschnitt = SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 0,
            laenge: 800,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: crate::schnitt::Kurve::Linear,
            ausblend_kurve: crate::schnitt::Kurve::Linear,
        };
        let generation = clip_absicht(&state, adresse, belegt);
        assert!(matches!(
            lade_clip(
                &state,
                807,
                adresse,
                belegt,
                pfad.to_string_lossy().into_owned(),
                ausschnitt,
                generation,
            )
            .await,
            Event::Ok { id: 807 }
        ));
        while ring.pop().is_ok() {}

        let seq = state.seq(adresse);
        let vorher_generationen = [
            seq.seq_clip_generation(Stimme::Kick),
            seq.seq_clip_generation(Stimme::Snare),
        ];
        let vorher_tracks = seq.seq_clip_tracks();
        assert!(vorher_tracks[Stimme::Kick.index()].is_some());
        assert!(vorher_tracks[Stimme::Snare.index()].is_none());

        let result = clip_stapel_absicht(
            &state,
            808,
            adresse,
            vec![
                stapel_clip(0, &pfad.to_string_lossy()),
                stapel_clip(1, &pfad.to_string_lossy()),
            ],
            true,
            None,
        );
        assert!(matches!(
            result.map_err(VorbereitungsFehler::ereignis),
            Err(Event::Error {
                code: ErrorCode::Verworfen,
                ..
            })
        ));
        assert_eq!(
            [
                seq.seq_clip_generation(Stimme::Kick),
                seq.seq_clip_generation(Stimme::Snare),
            ],
            vorher_generationen,
            "die abgelehnte Absicht reserviert keine Padgeneration"
        );
        let nachher_tracks = seq.seq_clip_tracks();
        assert!(Arc::ptr_eq(
            vorher_tracks[Stimme::Kick.index()].as_ref().unwrap(),
            nachher_tracks[Stimme::Kick.index()].as_ref().unwrap()
        ));
        assert!(nachher_tracks[Stimme::Snare.index()].is_none());
        assert!(ring.pop().is_err(), "kein Teil des Stapels wurde gesendet");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clipstapel_nur_leer_prueft_belegung_unmittelbar_vor_publish() {
        let ordner = crate::testordner::Testordner::neu("slice-stapel-nur-leer-publish");
        let pfad = ordner.join("zwischenzeitlich.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&vec![0.125; 2_000]).unwrap();
        writer.sichere().unwrap();
        drop(writer);

        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Global;
        let seq = state.seq(adresse);
        let alte_generation = seq.seq_clip_generation(Stimme::Kick);
        let zwischenstand = bereite_vor(
            &state,
            810,
            adresse,
            Stimme::Kick,
            pfad.to_string_lossy().into_owned(),
            SliceWahl {
                ausschnitt: SampleAusschnitt {
                    abtastrate: 48_000,
                    anfang: 0,
                    laenge: 300,
                    einblend_frames: 0,
                    ausblend_frames: 0,
                    einblend_kurve: Kurve::Linear,
                    ausblend_kurve: Kurve::Linear,
                },
                quellen_fassung: None,
            },
            alte_generation,
        )
        .await
        .unwrap();
        let absicht = clip_stapel_absicht(
            &state,
            809,
            adresse,
            vec![
                stapel_clip(0, &pfad.to_string_lossy()),
                stapel_clip(1, &pfad.to_string_lossy()),
            ],
            true,
            None,
        )
        .unwrap();
        let anderes_pad = Arc::clone(&zwischenstand.spiegel);
        zwischenstand.in_spiegel(&state, adresse, Stimme::Kick);
        let generationen = [
            seq.seq_clip_generation(Stimme::Kick),
            seq.seq_clip_generation(Stimme::Snare),
        ];

        let ergebnis = lade_clip_stapel(&state, 809, absicht).await;
        assert!(
            matches!(
                &ergebnis,
                Event::Error {
                    code: ErrorCode::Verworfen,
                    ..
                }
            ),
            "unerwartetes Event beim nurLeer-Publishguard: {ergebnis:?}"
        );
        assert!(
            ring.pop().is_err(),
            "der Stapel wurde nicht teilweise gesendet"
        );
        assert_eq!(
            [
                seq.seq_clip_generation(Stimme::Kick),
                seq.seq_clip_generation(Stimme::Snare),
            ],
            generationen,
            "die abgelehnte Publish-Pruefung aendert keine Generation"
        );
        let tracks = seq.seq_clip_tracks();
        assert!(Arc::ptr_eq(
            tracks[Stimme::Kick.index()].as_ref().unwrap(),
            &anderes_pad
        ));
        assert!(tracks[Stimme::Snare.index()].is_none());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clipstapel_rueckweg_stellt_arc_lease_frames_und_leeres_pad_wieder_her() {
        let ordner = crate::testordner::Testordner::neu("slice-stapel-rueckweg");
        let alt_pfad = ordner.join("alt.wav");
        let neu_pfad = ordner.join("neu.wav");
        for (pfad, sample) in [(&alt_pfad, [0.125, -0.25]), (&neu_pfad, [0.5, 0.375])] {
            let mut writer =
                crate::aufnahme::WavSchreiber::neu_mit_bits(pfad, 48_000, 2, 32).unwrap();
            writer
                .schreibe(
                    &std::iter::repeat_n(sample, 4_000)
                        .flatten()
                        .collect::<Vec<_>>(),
                )
                .unwrap();
            writer.sichere().unwrap();
        }
        let (state, mut ring) = super::super::tests::zustand_mit_ring(128);
        state.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Global;
        let seq = state.seq(adresse);
        let alt_ausschnitt = SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 317,
            laenge: 901,
            einblend_frames: 17,
            ausblend_frames: 29,
            einblend_kurve: Kurve::Linear,
            ausblend_kurve: Kurve::Linear,
        };
        let alt_gen = clip_absicht(&state, adresse, Stimme::Kick);
        assert!(matches!(
            lade_clip(
                &state,
                811,
                adresse,
                Stimme::Kick,
                alt_pfad.to_string_lossy().into_owned(),
                alt_ausschnitt,
                alt_gen,
            )
            .await,
            Event::Ok { id: 811 }
        ));
        while ring.pop().is_ok() {}
        let vorher = seq.seq_clip_rueckweg_clip(Stimme::Kick);
        let vorher_track = vorher.track.as_ref().unwrap().clone();
        let vorher_leihe = vorher.leihe.as_ref().unwrap().clone();
        assert_eq!(vorher_track.frame(100), (0.125, -0.25));

        let mut muster = seq.seq_muster();
        muster[Stimme::Kick.index()][7] = true;
        seq.setze_seq_muster(muster);
        let muster_vorher = seq.seq_muster();
        let rueckweg_id = "0123456789abcdef0123456789abcdef";
        let absicht = clip_stapel_absicht(
            &state,
            812,
            adresse,
            vec![
                stapel_clip(0, &neu_pfad.to_string_lossy()),
                stapel_clip(1, &neu_pfad.to_string_lossy()),
            ],
            false,
            Some(rueckweg_id.into()),
        )
        .unwrap();
        assert!(matches!(
            lade_clip_stapel(&state, 812, absicht).await,
            Event::Ok { id: 812 }
        ));
        while ring.pop().is_ok() {}
        let generation_nachher = seq.seq_clip_generation(Stimme::Kick);
        let neu_track = seq.seq_clip_tracks()[Stimme::Kick.index()].clone().unwrap();
        assert!(!Arc::ptr_eq(&vorher_track, &neu_track));
        assert!(seq.seq_clip_tracks()[Stimme::Snare.index()].is_some());

        assert!(matches!(
            clip_stapel_zurueck(&state, 813, adresse, rueckweg_id),
            Event::Ok { id: 813 }
        ));
        let mut echte_kick = false;
        let mut snare_leer = false;
        while let Ok(befehl) = ring.pop() {
            match befehl {
                AudioBefehl::Seq(
                    Seqadresse::Global,
                    SeqBefehl::Clip(Stimme::Kick, Some(track)),
                ) => {
                    assert!(Arc::ptr_eq(&track, &vorher_track));
                    echte_kick = true;
                }
                AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Clip(Stimme::Snare, None)) => {
                    snare_leer = true;
                }
                sonst => panic!("Rueckweg fasst nur die Sample-Pads an: {sonst:?}"),
            }
        }
        assert!(echte_kick && snare_leer);
        assert_eq!(
            seq.seq_clip_generation(Stimme::Kick),
            generation_nachher + 1
        );
        let wieder = seq.seq_clip_rueckweg_clip(Stimme::Kick);
        assert_eq!(wieder.name, vorher.name);
        assert_eq!(wieder.pfad, vorher.pfad);
        assert_eq!(wieder.ausschnitt, Some(alt_ausschnitt));
        assert!(Arc::ptr_eq(wieder.track.as_ref().unwrap(), &vorher_track));
        assert_eq!(
            wieder.leihe.as_ref().unwrap().schluessel(),
            vorher_leihe.schluessel()
        );
        assert_eq!(wieder.track.as_ref().unwrap().frame(100), (0.125, -0.25));
        let snare = seq.seq_clip_rueckweg_clip(Stimme::Snare);
        assert!(snare.name.is_none() && snare.pfad.is_none() && snare.track.is_none());
        assert!(snare.leihe.is_none() && snare.ausschnitt.is_none());
        assert_eq!(
            seq.seq_muster(),
            muster_vorher,
            "Steps bleiben unangetastet"
        );
        assert!(state.seq_clip_rueckweg().is_none(), "Token wird verbraucht");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clipstapel_rueckweg_haelt_queuefehler_fuer_retry_und_verwirft_neue_padwahl() {
        let ordner = crate::testordner::Testordner::neu("slice-stapel-rueckweg-konflikt");
        let pfad = ordner.join("quelle.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&vec![0.25; 2_000]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let rueckweg_id = "fedcba9876543210fedcba9876543210";
        let absicht = clip_stapel_absicht(
            &state,
            814,
            Seqadresse::Global,
            vec![stapel_clip(0, &pfad.to_string_lossy())],
            false,
            Some(rueckweg_id.into()),
        )
        .unwrap();
        assert!(matches!(
            lade_clip_stapel(&state, 814, absicht).await,
            Event::Ok { id: 814 }
        ));
        while ring.pop().is_ok() {}
        let vorher = state.seq(Seqadresse::Global).seq_clip_tracks()[Stimme::Kick.index()]
            .clone()
            .unwrap();

        state.audio().as_ref().unwrap().ring_vollschreiben();
        assert!(matches!(
            clip_stapel_zurueck(&state, 815, Seqadresse::Global, rueckweg_id),
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert!(
            state.seq_clip_rueckweg().is_some(),
            "Queuefehler behaelt das Token"
        );
        assert!(Arc::ptr_eq(
            &vorher,
            state.seq(Seqadresse::Global).seq_clip_tracks()[Stimme::Kick.index()]
                .as_ref()
                .unwrap()
        ));
        while ring.pop().is_ok() {}

        clip_absicht(&state, Seqadresse::Global, Stimme::Kick);
        assert!(matches!(
            clip_stapel_zurueck(&state, 816, Seqadresse::Global, rueckweg_id),
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        assert!(
            state.seq_clip_rueckweg().is_none(),
            "neue Padwahl verwirft den alten Token"
        );
        assert!(ring.pop().is_err());
        assert!(Arc::ptr_eq(
            &vorher,
            state.seq(Seqadresse::Global).seq_clip_tracks()[Stimme::Kick.index()]
                .as_ref()
                .unwrap()
        ));
    }

    #[test]
    fn einzelclipabsicht_kann_batch_generation_nicht_zwischen_pruefung_und_publish_ueberholen() {
        use std::sync::mpsc;
        use std::time::Duration;

        let (state, _ring) = super::super::tests::zustand_mit_ring(64);
        let batch_state = Arc::clone(&state);
        let (geprueft_senden, geprueft_empfangen) = mpsc::channel();
        let (publish_freigeben, publish_warten) = mpsc::channel();
        let batch = std::thread::spawn(move || {
            batch_state.in_audio_spiegel_folge(|| {
                let generation = batch_state
                    .seq(Seqadresse::Global)
                    .seq_clip_generation(Stimme::Kick);
                geprueft_senden.send(generation).unwrap();
                publish_warten.recv().unwrap();
                let direkt_vor_publish = batch_state
                    .seq(Seqadresse::Global)
                    .seq_clip_generation(Stimme::Kick);
                (generation, direkt_vor_publish)
            })
        });
        let vorher = geprueft_empfangen.recv().unwrap();

        let intent_state = Arc::clone(&state);
        let (intent_start, intent_begonnen) = mpsc::channel();
        let (intent_fertig, intent_empfangen) = mpsc::channel();
        let intent = std::thread::spawn(move || {
            intent_start.send(()).unwrap();
            let generation = clip_absicht(&intent_state, Seqadresse::Global, Stimme::Kick);
            intent_fertig.send(generation).unwrap();
        });
        intent_begonnen.recv().unwrap();
        let absicht_wartete = matches!(
            intent_empfangen.recv_timeout(Duration::from_millis(50)),
            Err(mpsc::RecvTimeoutError::Timeout)
        );

        publish_freigeben.send(()).unwrap();
        let (geprueft, publish_generation) = batch.join().unwrap();
        let danach = intent_empfangen.recv().unwrap();
        intent.join().unwrap();
        assert_eq!(geprueft, vorher);
        assert!(
            absicht_wartete,
            "Einzelclipabsicht muss bis hinter die laufende Publishfolge warten"
        );
        assert_eq!(
            publish_generation, vorher,
            "Prüfung und Publish sind unteilbar"
        );
        assert_eq!(danach, vorher + 1, "die neue Absicht gewinnt erst danach");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clipstapel_zweiter_quellenfehler_veroeffentlicht_keinen_ersten_clip() {
        let ordner = crate::testordner::Testordner::neu("slice-stapel-zweiter-fehler");
        let pfad = ordner.join("quelle.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&vec![0.25; 2_000]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let alt = state.seq(Seqadresse::Global).seq_clip_tracks();
        let absicht = clip_stapel_absicht(
            &state,
            804,
            Seqadresse::Global,
            vec![
                stapel_clip(0, &pfad.to_string_lossy()),
                stapel_clip(1, &ordner.join("fehlt.wav").to_string_lossy()),
            ],
            false,
            None,
        )
        .unwrap();
        assert!(matches!(
            lade_clip_stapel(&state, 804, absicht).await,
            Event::Error { .. }
        ));
        assert!(
            ring.pop().is_err(),
            "der erste vorbereitete Clip wurde nicht gesendet"
        );
        assert!(
            state
                .seq(Seqadresse::Global)
                .seq_clip_tracks()
                .iter()
                .zip(alt)
                .all(|(a, b)| match (a, b) {
                    (Some(a), Some(b)) => Arc::ptr_eq(a, &b),
                    (None, None) => true,
                    _ => false,
                })
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn clipstapel_verwirft_alte_padabsicht_und_queuevoll_ohne_spiegelmutation() {
        let ordner = crate::testordner::Testordner::neu("slice-stapel-absicht-queue");
        let pfad = ordner.join("quelle.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&vec![0.25; 2_000]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let absicht = clip_stapel_absicht(
            &state,
            805,
            Seqadresse::Global,
            vec![
                stapel_clip(0, &pfad.to_string_lossy()),
                stapel_clip(1, &pfad.to_string_lossy()),
            ],
            false,
            None,
        )
        .unwrap();
        state
            .seq(Seqadresse::Global)
            .neue_seq_clip_generation(Stimme::Snare);
        assert!(matches!(
            lade_clip_stapel(&state, 805, absicht).await,
            Event::Error { .. }
        ));
        assert!(ring.pop().is_err());
        assert!(
            state
                .seq(Seqadresse::Global)
                .seq_clip_tracks()
                .iter()
                .all(Option::is_none)
        );

        let absicht = clip_stapel_absicht(
            &state,
            806,
            Seqadresse::Global,
            vec![
                stapel_clip(0, &pfad.to_string_lossy()),
                stapel_clip(1, &pfad.to_string_lossy()),
            ],
            false,
            None,
        )
        .unwrap();
        state.audio().as_ref().unwrap().ring_vollschreiben();
        assert!(matches!(
            lade_clip_stapel(&state, 806, absicht).await,
            Event::Error { .. }
        ));
        assert!(
            state
                .seq(Seqadresse::Global)
                .seq_clip_tracks()
                .iter()
                .all(Option::is_none)
        );
    }

    #[test]
    fn deckziel_braucht_einen_kasten_und_jeder_quellenwechsel_verwirft_alte_decoder() {
        use crate::deck::DeckId;
        use crate::server::protocol::Deckinhalt;
        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        let adresse = Seqadresse::Deck(DeckId::A);
        assert!(pruefe_ziel(&state, adresse).is_err());
        assert!(pruefe_ziel(&state, Seqadresse::Global).is_ok());
        state.setze_deck_inhalt(DeckId::A, Deckinhalt::Sequenzer);
        assert!(pruefe_ziel(&state, adresse).is_ok());
        let alt: Vec<_> = Stimme::alle_bis(crate::audio::MAX_STIMMEN)
            .map(|s| state.seq(adresse).seq_clip_generation(s))
            .collect();
        let muster_alt = state.seq(adresse).seq_muster_generation();
        state.setze_deck_inhalt(DeckId::A, Deckinhalt::Track);
        state.setze_deck_inhalt(DeckId::A, Deckinhalt::Sequenzer);
        for (i, s) in Stimme::alle_bis(crate::audio::MAX_STIMMEN).enumerate() {
            assert!(state.seq(adresse).seq_clip_generation(s) > alt[i]);
        }
        assert!(state.seq(adresse).seq_muster_generation() > muster_alt);
        assert!(ring.pop().is_err());
        assert!(pruefe_ziel(&state, Seqadresse::Deck(DeckId::neu(15).unwrap())).is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn vier_ausschnitte_sind_vier_echte_padquellen_und_bleiben_beim_ratewechsel() {
        let ordner = crate::testordner::Testordner::neu("slice-pads-vier");
        let pfad = ordner.join("quelle.wav");
        let pcm: Vec<f32> = (0..12_000usize)
            .flat_map(|n| {
                let x = ((n / 3_000) + 1) as f32 * 0.125;
                [x, x]
            })
            .collect();
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&pcm).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        for (nr, ziel) in Stimme::alle_bis(4).enumerate() {
            let wahl = SampleAusschnitt {
                abtastrate: 48_000,
                anfang: nr as u64 * 3_000 + 120,
                laenge: 1_000,
                einblend_frames: 20,
                ausblend_frames: 20,
                einblend_kurve: Kurve::Linear,
                ausblend_kurve: Kurve::SKurve,
            };
            let generation = state.seq(Seqadresse::Global).neue_seq_clip_generation(ziel);
            assert!(matches!(
                lade_clip(
                    &state,
                    nr as u32 + 1,
                    Seqadresse::Global,
                    ziel,
                    pfad.to_string_lossy().into_owned(),
                    wahl,
                    generation
                )
                .await,
                Event::Ok { .. }
            ));
            let spiegel = state.seq(Seqadresse::Global).seq_clip_tracks()[ziel.index()]
                .clone()
                .unwrap();
            assert_eq!(spiegel.frames(), 1_000, "kein Ganzdatei-Start");
            assert_eq!(
                spiegel.frame(400),
                (((nr + 1) as f32 * 0.125), ((nr + 1) as f32 * 0.125))
            );
            assert_eq!(
                state.seq(Seqadresse::Global).seq_clip_ausschnitte()[ziel.index()],
                Some(wahl)
            );
            let mut gesehen = false;
            while let Ok(befehl) = ring.pop() {
                if let AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Clip(stimme, Some(puffer))) =
                    befehl
                {
                    assert_eq!(stimme, ziel);
                    assert!(
                        Arc::ptr_eq(&puffer, &spiegel),
                        "bei gleicher Rate nur ein Ausschnittpuffer"
                    );
                    gesehen = true;
                }
            }
            assert!(gesehen, "Ausschnitt fehlt im echten Sendepuffer");
        }
        let vor_rate = state.seq(Seqadresse::Global).seq_clip_ausschnitte();
        let auf = crate::server::geraetewechsel::momentaufnahme(&state).unwrap();
        let wandlungen = crate::server::geraetewechsel::clips_fuer_rate(&state, 96_000)
            .await
            .expect("gleiche Source trägt die höhere Zielrate");
        let befehle =
            crate::server::geraetewechsel::befehle_mit_clipwandlung(&auf, 96_000.0, &wandlungen);
        for (nr, stimme) in Stimme::alle_bis(4).enumerate() {
            let gewandelt = befehle
                .iter()
                .find_map(|b| match b {
                    AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Clip(s, Some(p)))
                        if *s == stimme =>
                    {
                        Some(p)
                    }
                    _ => None,
                })
                .expect("der Neuaufbau enthält jeden Slice");
            assert_eq!(gewandelt.abtastrate(), 48_000);
            assert!(gewandelt.sampler_passt_fuer_rate(96_000));
            assert_eq!(gewandelt.frames(), 1_000);
            assert!(
                (gewandelt.frame(800).0 - (nr + 1) as f32 * 0.125).abs() < 1e-5,
                "keine weitere Hülle beim Neuaufbau"
            );
        }
        assert_eq!(
            state.seq(Seqadresse::Global).seq_clip_ausschnitte(),
            vor_rate,
            "Originalframegrenzen wandern nicht mit dem Gerät"
        );
        for p in state
            .seq(Seqadresse::Global)
            .seq_clip_tracks()
            .iter()
            .take(4)
        {
            assert_eq!(
                p.as_ref().unwrap().abtastrate(),
                48_000,
                "Spiegel behält Originalrate"
            );
            assert_eq!(p.as_ref().unwrap().frames(), 1_000);
        }
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn vier_deckslices_speichern_und_laden_nur_dieses_deck_mit_demselben_pcm() {
        use crate::deck::DeckId;
        use crate::server::protocol::{Command, Deckinhalt, Stimmwahl};
        let ordner = crate::testordner::Testordner::neu("slice-deck-roundtrip");
        let pfad = ordner.join("quelle.wav");
        let pcm: Vec<f32> = (0..12_000usize)
            .flat_map(|n| {
                let x = ((n / 3_000) + 1) as f32 * 0.04;
                [x, x]
            })
            .collect();
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&pcm).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(4096);
        state.erlaube_wurzel(ordner.to_path_buf());
        let adresse = Seqadresse::Deck(DeckId::A);
        assert!(matches!(
            super::super::beantworte(
                &state,
                Command::DeckInhalt {
                    id: 101,
                    deck: DeckId::A,
                    inhalt: Deckinhalt::Sequenzer
                }
            ),
            Event::Ok { .. }
        ));
        for (nr, s) in Stimme::alle_bis(4).enumerate() {
            let wahl = SampleAusschnitt {
                abtastrate: 48_000,
                anfang: nr as u64 * 3_000 + 120,
                laenge: 1_000,
                einblend_frames: 20,
                ausblend_frames: 20,
                einblend_kurve: Kurve::Linear,
                ausblend_kurve: Kurve::SKurve,
            };
            let generation = state.seq(adresse).neue_seq_clip_generation(s);
            assert!(matches!(
                lade_clip(
                    &state,
                    nr as u32 + 102,
                    adresse,
                    s,
                    pfad.to_string_lossy().into_owned(),
                    wahl,
                    generation
                )
                .await,
                Event::Ok { .. }
            ));
            state.seq(adresse).setze_seq_schritt(s, 0, true);
            assert!(
                state
                    .audio()
                    .as_ref()
                    .unwrap()
                    .sende(SeqBefehl::Schritt(s, 0, true).an(adresse))
            );
        }
        assert!(matches!(
            super::super::beantworte(
                &state,
                Command::SeqStimmeGain {
                    id: 108,
                    stimme: Stimmwahl::KICK,
                    gain_db: -9.0,
                    seq_deck: Some(DeckId::A),
                    stimmen: None,
                    fahrt_aus: false,
                    fahrt_aus_platz: None,
                    griff: None,
                }
            ),
            Event::Ok { .. }
        ));
        let gespeichert = state
            .in_audio_spiegel_folge(|| crate::muster::momentaufnahme(&state, "Deck Vier", adresse))
            .unwrap();
        let datei = ordner.join("deck-muster.json");
        std::fs::write(&datei, serde_json::to_vec(&gespeichert).unwrap()).unwrap();
        let gespeichert = serde_json::from_slice(&std::fs::read(&datei).unwrap()).unwrap();
        let mut vorher = crate::audio::Mixer::neu(48_000.0);
        while let Ok(b) = ring.pop() {
            drop(vorher.befehl(b));
        }
        let global_vorher = state.seq(Seqadresse::Global).seq_muster();
        let deck_b = state.seq(Seqadresse::Deck(DeckId::B)).seq_clip_tracks();
        state
            .seq(adresse)
            .setze_seq_muster([[false; crate::audio::SCHRITTE]; crate::audio::MAX_STIMMEN]);
        for s in Stimme::alle_bis(4) {
            state.seq(adresse).setze_seq_clip(s, None);
        }
        let absicht = muster_absicht(&state, adresse);
        let vorbereitet =
            crate::muster::bereite_gespeichertes_vor_an(gespeichert, adresse).unwrap();
        assert!(matches!(
            lade_muster_vorbereitet(&state, 109, vorbereitet, absicht).await,
            Event::Ok { id: 109 }
        ));
        assert_eq!(state.seq(Seqadresse::Global).seq_muster(), global_vorher);
        assert!(
            state
                .seq(Seqadresse::Deck(DeckId::B))
                .seq_clip_tracks()
                .iter()
                .zip(deck_b)
                .all(|(a, b)| a.is_none() && b.is_none())
        );
        assert_eq!(
            state.seq_mischung(adresse).seq_stimme_gain_db[Stimme::Kick.index()],
            -9.0
        );
        let mut nachher = crate::audio::Mixer::neu(48_000.0);
        drop(nachher.befehl(AudioBefehl::SeqDeckSetzen(
            DeckId::A,
            Some(Box::new(crate::audio::Sequenzer::neu(48_000.0))),
        )));
        let mut fachliche_deckbefehle = 0;
        while let Ok(b) = ring.pop() {
            if matches!(b, AudioBefehl::Zeitmarke(_)) {
                continue;
            }
            assert!(
                matches!(b, AudioBefehl::Seq(Seqadresse::Deck(DeckId::A), _)),
                "Fachlicher Befehl wurde umgeleitet: {b:?}"
            );
            fachliche_deckbefehle += 1;
            drop(nachher.befehl(b));
        }
        assert!(
            fachliche_deckbefehle > 16,
            "Vollständiger Deckmusterstapel wurde tatsächlich angewendet"
        );
        for (nr, p) in state
            .seq(adresse)
            .seq_clip_tracks()
            .iter()
            .take(4)
            .enumerate()
        {
            let p = p.as_ref().unwrap();
            assert_eq!(p.frames(), 1_000);
            assert_eq!(
                p.frame(400),
                ((nr + 1) as f32 * 0.04, (nr + 1) as f32 * 0.04)
            );
        }
        let mut warm = vec![0.0; 960];
        for _ in 0..40 {
            vorher.rendere_mit_bussen_ereignissen(&mut warm, 2, None, None, None);
            nachher.rendere_mit_bussen_ereignissen(&mut warm, 2, None, None, None);
        }
        drop(vorher.befehl(SeqBefehl::Start.an(adresse)));
        drop(nachher.befehl(SeqBefehl::Start.an(adresse)));
        let mut a = vec![0.0; 4_800];
        let mut b = vec![0.0; 4_800];
        vorher.rendere_mit_bussen_ereignissen(&mut a, 2, None, None, None);
        nachher.rendere_mit_bussen_ereignissen(&mut b, 2, None, None, None);
        assert!(
            a.iter().any(|x| x.abs() > 0.001),
            "echte klingende Kontrolle"
        );
        assert!(
            a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-6),
            "Deck-Rückweg verändert PCM"
        );
        let auf = crate::server::geraetewechsel::momentaufnahme(&state).unwrap();
        let befehle = crate::server::geraetewechsel::befehle(&auf, 48_000.0);
        assert!(befehle.iter().any(|b| matches!(b, AudioBefehl::Seq(Seqadresse::Deck(DeckId::A), SeqBefehl::StimmeGain(Stimme::Kick,g)) if (*g-crate::audio::stimme_faktor(-9.0)).abs()<1e-6)), "Deckpegel übersteht den Gerätewechsel");
    }

    #[test]
    fn sichern_nach_ok_und_vor_callback_liest_angenommenes_tempo_note_und_stimmen() {
        use crate::deck::DeckId;
        use crate::server::protocol::{Command, Deckinhalt};
        for adresse in [Seqadresse::Global, Seqadresse::Deck(DeckId::A)] {
            let (state, mut ring) = super::super::tests::zustand_mit_ring(4096);
            let seq_deck = match adresse {
                Seqadresse::Global => None,
                Seqadresse::Deck(d) => Some(d),
            };
            if let Some(d) = seq_deck {
                assert!(matches!(
                    super::super::beantworte(
                        &state,
                        Command::DeckInhalt {
                            id: 120,
                            deck: d,
                            inhalt: Deckinhalt::Sequenzer
                        }
                    ),
                    Event::Ok { .. }
                ));
            }
            for cmd in [
                Command::SeqBpm {
                    id: 121,
                    bpm: 145.0,
                    seq_deck,
                },
                Command::SeqNote {
                    id: 122,
                    note: 51,
                    seq_deck,
                },
                Command::SeqVoices {
                    id: 123,
                    anzahl: 12,
                    seq_deck,
                },
            ] {
                assert!(matches!(
                    super::super::beantworte(&state, cmd),
                    Event::Ok { .. }
                ));
            }
            // Kein Callback hat den Ring gelesen; der angeforderte Stand ist schon verbindlich.
            let m = state
                .in_audio_spiegel_folge(|| {
                    crate::muster::momentaufnahme(&state, "Vor Callback", adresse)
                })
                .unwrap();
            assert_eq!((m.bpm, m.note, m.stimmen), (145.0, 51, 12));
            assert!(ring.pop().is_ok());
            state.seq(adresse).setze_seq_note(Stimme::Bass, 0, 57);
            let m = state
                .in_audio_spiegel_folge(|| {
                    crate::muster::momentaufnahme(&state, "Vor Callback", adresse)
                })
                .unwrap();
            assert_eq!(m.note, 51, "Basisnote wird nicht mit Schritt 0 verwechselt");
            assert_eq!(m.noten[0], 57);
        }
    }

    fn gespeichertes_muster() -> crate::server::protocol::GespeichertesMuster {
        serde_json::from_value(serde_json::json!({
            "id": "atomic-reload", "name": "atomic-reload", "bpm": 133.0,
            "note": 41, "gainDb": -9.0, "muster": [[true, false, true]]
        }))
        .unwrap()
    }

    #[tokio::test]
    async fn voller_ring_laedt_keinen_halben_musterstand() {
        let (state, mut ring) = super::super::tests::zustand_mit_ring(8);
        let muster_alt = state.seq(Seqadresse::Global).seq_muster();
        let gain_alt = state.mischung().seq_gain_db;
        let absicht = muster_absicht(&state, Seqadresse::Global);
        let vorbereitet = crate::muster::bereite_gespeichertes_vor(gespeichertes_muster()).unwrap();
        assert!(matches!(
            lade_muster_vorbereitet(&state, 71, vorbereitet, absicht).await,
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert_eq!(state.seq(Seqadresse::Global).seq_muster(), muster_alt);
        assert_eq!(state.mischung().seq_gain_db, gain_alt);
        assert!(
            ring.pop().is_err(),
            "auch der Callback erhält kein Teilmuster"
        );
    }

    #[tokio::test]
    async fn juengere_padwahl_der_sechzehnten_stimme_verwirft_den_ganzen_reload() {
        let (state, mut ring) = super::super::tests::zustand_mit_ring(4096);
        let alt = state.seq(Seqadresse::Global).seq_muster();
        let absicht = muster_absicht(&state, Seqadresse::Global);
        let sechzehn = Stimme::alle_bis(crate::audio::MAX_STIMMEN).last().unwrap();
        state
            .seq(Seqadresse::Global)
            .neue_seq_clip_generation(sechzehn);
        let vorbereitet = crate::muster::bereite_gespeichertes_vor(gespeichertes_muster()).unwrap();
        assert!(matches!(
            lade_muster_vorbereitet(&state, 72, vorbereitet, absicht).await,
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert_eq!(state.seq(Seqadresse::Global).seq_muster(), alt);
        assert!(ring.pop().is_err());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gespeicherte_vier_slices_laden_mit_dem_muster_als_ein_stapel() {
        let ordner = crate::testordner::Testordner::neu("slice-muster-reload");
        let pfad = ordner.join("quelle.wav");
        let pcm: Vec<f32> = (0..12_000usize)
            .flat_map(|n| {
                let x = ((n / 3_000) + 1) as f32 * 0.125;
                [x, x]
            })
            .collect();
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&pcm).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let mut m = gespeichertes_muster();
        for nr in 0..4 {
            m.clip_pfade.push(Some(pfad.to_string_lossy().into_owned()));
            m.clip_ausschnitte.push(Some(SampleAusschnitt {
                abtastrate: 48_000,
                anfang: nr * 3_000 + 120,
                laenge: 1_000,
                einblend_frames: 20,
                ausblend_frames: 20,
                einblend_kurve: Kurve::Linear,
                ausblend_kurve: Kurve::SKurve,
            }));
        }
        let text = serde_json::to_string(&m).unwrap();
        let m = serde_json::from_str(&text).unwrap();
        let (state, mut ring) = super::super::tests::zustand_mit_ring(4096);
        state.erlaube_wurzel(ordner.to_path_buf());
        let absicht = muster_absicht(&state, Seqadresse::Global);
        let vorbereitet = crate::muster::bereite_gespeichertes_vor(m).unwrap();
        assert!(matches!(
            lade_muster_vorbereitet(&state, 73, vorbereitet, absicht).await,
            Event::Ok { id: 73 }
        ));
        assert!(state.seq(Seqadresse::Global).seq_muster()[0][0]);
        assert_eq!(
            state.mischung().seq_gain_db,
            crate::audio::SEQ_START_GAIN_DB,
            "der Hörpegel bleibt, wo er steht"
        );
        let puffer = state.seq(Seqadresse::Global).seq_clip_tracks();
        for (nr, p) in puffer.iter().take(4).enumerate() {
            let p = p.as_ref().unwrap();
            assert_eq!(p.frames(), 1_000);
            assert_eq!(
                p.frame(400),
                (((nr + 1) as f32 * 0.125), ((nr + 1) as f32 * 0.125))
            );
        }
        assert!(puffer.iter().skip(4).all(Option::is_none));
        let mut clips = 0;
        while let Ok(b) = ring.pop() {
            if matches!(
                b,
                AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Clip(_, _))
            ) {
                clips += 1;
            }
        }
        assert_eq!(
            clips,
            crate::audio::MAX_STIMMEN,
            "auch unbelegte Pads werden atomar gelöscht"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn geraetewechsel_nach_vorbereitung_sendet_keinen_falsch_getakteten_slice() {
        let ordner = crate::testordner::Testordner::neu("slice-rate-drift");
        let pfad = ordner.join("quelle.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
        writer.schreibe(&vec![0.25; 2_000]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let (state, mut alter_ring) = super::super::tests::zustand_mit_ring(64);
        state.erlaube_wurzel(ordner.to_path_buf());
        let generation = state
            .seq(Seqadresse::Global)
            .neue_seq_clip_generation(Stimme::Kick);
        let wahl = SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 0,
            laenge: 1_000,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: Kurve::Linear,
            ausblend_kurve: Kurve::Linear,
        };
        let vorbereitet = bereite_vor(
            &state,
            74,
            Seqadresse::Global,
            Stimme::Kick,
            pfad.to_string_lossy().into_owned(),
            wahl,
            generation,
        )
        .await
        .unwrap();
        let (mut neu, mut neuer_ring) = crate::audio::AudioHandle::fuer_test(64);
        assert!(vorbereitet.callback.sampler_passt_fuer_rate(48_000));
        assert!(vorbereitet.callback.sampler_passt_fuer_rate(96_000));
        assert!(!vorbereitet.callback.sampler_passt_fuer_rate(44_100));
        neu.abtastrate = 44_100;
        drop(state.tausche_audio(neu));
        assert!(matches!(
            uebernehme_clip(
                &state,
                74,
                Seqadresse::Global,
                Stimme::Kick,
                vorbereitet,
                generation
            ),
            Event::Error {
                code: ErrorCode::Ueberlastet,
                ..
            }
        ));
        assert!(alter_ring.pop().is_err());
        assert!(neuer_ring.pop().is_err());
        assert!(state.seq(Seqadresse::Global).seq_clip_tracks()[Stimme::Kick.index()].is_none());
        assert!(
            state.seq(Seqadresse::Global).seq_clip_ausschnitte()[Stimme::Kick.index()].is_none()
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn slice_worker_liest_gehaltene_fassung_und_neue_padwahl_liest_rename_fassung() {
        let o = crate::testordner::Testordner::neu("gehaltene-slice-generation");
        let pfad = o.join("held-slice-original.wav");
        let neu = o.join("held-slice-ersatz.wav");
        let schreibe = |p: &std::path::Path, paar: [f32; 2]| {
            let mut w = crate::aufnahme::WavSchreiber::neu_mit_bits(p, 48_000, 2, 32).unwrap();
            let pcm: Vec<f32> = std::iter::repeat_n(paar, 4_000).flatten().collect();
            w.schreibe(&pcm).unwrap();
            w.sichere().unwrap();
        };
        schreibe(&pfad, [0.125, -0.0625]);
        schreibe(&neu, [0.375, -0.25]);
        let (state, mut ring) = super::super::tests::zustand_mit_ring(128);
        state.erlaube_wurzel(o.to_path_buf());
        let adresse = Seqadresse::Global;
        let ziel = Stimme::Kick;
        let wahl = SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 97,
            laenge: 1_000,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: Kurve::Linear,
            ausblend_kurve: Kurve::Linear,
        };
        let generation = state.seq(adresse).neue_seq_clip_generation(ziel);
        let tor = Arc::new(crate::ressourcen::haltepunkt::schliessen(&pfad));
        let worker = {
            let state = Arc::clone(&state);
            let p = pfad.to_string_lossy().into_owned();
            tokio::spawn(async move {
                bereite_vor(&state, 201, adresse, ziel, p, wahl, generation).await
            })
        };
        let warte = Arc::clone(&tor);
        assert!(
            tokio::task::spawn_blocking(
                move || warte.warte_bis_ein_leser_steht(std::time::Duration::from_secs(5))
            )
            .await
            .unwrap(),
            "echter Slicejob erreicht Tor nach Quellhaltung"
        );
        #[cfg(windows)]
        assert_eq!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(&pfad)
                .unwrap_err()
                .raw_os_error(),
            Some(32),
            "gehaltene Originalbytes verweigern fremdes Schreiben"
        );
        std::fs::rename(&neu, &pfad).expect("Rename erhält alte gehaltene Fassung");
        assert_eq!(
            crate::decode::lade(&pfad).unwrap().frame(400),
            (0.375, -0.25),
            "der Pfad trägt tatsächlich neue Bytes"
        );
        tor.oeffnen();
        let vorbereitet = worker.await.unwrap().unwrap();
        let alt = Arc::clone(&vorbereitet.callback);
        assert_eq!(
            vorbereitet.spiegel.frame(400),
            (0.125, -0.0625),
            "laufender Worker liest seinen gehaltenen Originalgriff"
        );
        assert!(matches!(
            uebernehme_clip(&state, 201, adresse, ziel, vorbereitet, generation),
            Event::Ok { .. }
        ));
        let generation = state.seq(adresse).neue_seq_clip_generation(ziel);
        let vorbereitet = bereite_vor(
            &state,
            202,
            adresse,
            ziel,
            pfad.to_string_lossy().into_owned(),
            wahl,
            generation,
        )
        .await
        .unwrap();
        assert_eq!(
            vorbereitet.spiegel.frame(400),
            (0.375, -0.25),
            "neue Padwahl ermittelt neue Dateigeneration trotz identischem Pfad und Slice"
        );
        assert!(matches!(
            uebernehme_clip(&state, 202, adresse, ziel, vorbereitet, generation),
            Event::Ok { .. }
        ));
        assert_eq!(
            state.seq(adresse).seq_clip_tracks()[ziel.index()]
                .as_ref()
                .unwrap()
                .frame(400),
            (0.375, -0.25)
        );
        assert_eq!(
            alt.frame(400),
            (0.125, -0.0625),
            "alte Callbackquelle bleibt stabil"
        );
        let mut quellen = Vec::new();
        while let Ok(b) = ring.pop() {
            if let AudioBefehl::Seq(a, SeqBefehl::Clip(s, Some(p))) = b {
                assert_eq!((a, s), (adresse, ziel));
                quellen.push(p.frame(400));
            }
        }
        assert_eq!(
            quellen,
            vec![(0.125, -0.0625), (0.375, -0.25)],
            "realer Sendepuffer hält beide angenommenen Quellfassungen in Reihenfolge"
        );
    }

    #[test]
    fn musterexport_nach_ok_und_vor_callback_nimmt_den_angenommenen_vollstand() {
        use crate::server::protocol::Command;
        use std::sync::atomic::Ordering;
        let (state, mut ring) = super::super::tests::zustand_mit_ring(4096);
        {
            let audio = state.audio();
            let t = audio.as_ref().unwrap().telemetrie();
            t.setze_seq_bpm(128.0);
            t.seq_note.store(36, Ordering::Relaxed);
            t.seq_stimmen.store(4, Ordering::Relaxed);
        }
        for cmd in [
            Command::SeqBpm {
                id: 141,
                bpm: 145.0,
                seq_deck: None,
            },
            Command::SeqNote {
                id: 142,
                note: 51,
                seq_deck: None,
            },
            Command::SeqVoices {
                id: 143,
                anzahl: 16,
                seq_deck: None,
            },
        ] {
            assert!(matches!(
                super::super::beantworte(&state, cmd),
                Event::Ok { .. }
            ));
        }
        let status = state.status().unwrap();
        assert_eq!(
            (
                status.sequenzer.bpm,
                status.sequenzer.note,
                status.sequenzer.stimmen
            ),
            (128.0, 36, 4),
            "Vorbedingung: kein Callback hat den Ring gelesen"
        );
        let eingefroren = crate::muster::auftrag_aus(&state, 1).unwrap();
        assert_eq!(
            (eingefroren.bpm, eingefroren.note, eingefroren.stimmen),
            (145.0, 51, 16)
        );
        assert_eq!(eingefroren.noten[Stimme::Bass.index()][0], 51);
        assert!(ring.pop().is_ok());
        assert!(matches!(
            super::super::beantworte(
                &state,
                Command::SeqBpm {
                    id: 144,
                    bpm: 101.0,
                    seq_deck: None
                }
            ),
            Event::Ok { .. }
        ));
        assert_eq!(
            eingefroren.bpm, 145.0,
            "Spätere Regler verändern den Exportauftrag nicht"
        );
    }
}
