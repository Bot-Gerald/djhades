//! Gerätewechsel im laufenden Betrieb.
//!
//! Steuer-Pfad.
//!
//! Ein Gerätewechsel darf nie in Stille enden.
//!
//! Was der neue Callback zurückbekommt, steht schon im `AppState`: die Mischung,
//! das Sequenzer-Muster, die Hotcues, und auch der dekodierte Track je Deck.

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

use tracing::{info, warn};

use super::protocol::Mischung;
use super::state::AppState;
use crate::audio::{MAX_STIMMEN, SCHRITTE, STARTSPUREN, Stimme, dsp};

/// Nicht `MAX_STIMMEN`. Fuer mehr Befehle zu schicken hiesse, sie in die Wachen
/// des Sequenzers laufen zu lassen: Sie taeten nichts und fuellten den Ring.
fn spuren_danach(s: &SeqInhalt) -> usize {
    usize::from(s.stimmen).max(STARTSPUREN)
}
use crate::commands::{AudioBefehl, SeqBefehl, SeqListe, Seqadresse};
use crate::deck::{DeckId, MAX_KANAELE};
use crate::decode::GeteilterTrack;

/// Quelle eines Decks fuer den Wiederaufbau. Residente Test-/Altquellen
/// teilen ihren Arc; produktive Langquellen teilen nur den kleinen
/// Steuerpfadgriff und erzeugen daraus ein frisches Vorhaltefenster.
#[derive(Clone)]
pub enum DeckWiederaufbauQuelle {
    Resident(GeteilterTrack),
    Stream(super::deck_stream::DeckStreamGriff),
}

pub struct DeckStand {
    /// Der dekodierte Track. `None`, wenn das Deck leer ist.
    pub track: Option<DeckWiederaufbauQuelle>,
    /// Position in Frames der Datei, nicht des Geräts. Damit übersteht sie
    /// einen Wechsel auf ein Gerät mit anderer Abtastrate.
    pub position: u64,
    pub laeuft: bool,
    /// Wird erst nach der vollständigen Wiederherstellung im neuen Handle bestätigt.
    pub transport_nummer: u64,
    /// Tempofaktor, 1,0 ist Originalgeschwindigkeit.
    pub pitch: f64,
    pub loop_an: bool,
    pub loop_naht_sanft: bool,
    pub loop_von: u64,
    pub loop_bis: u64,
    /// Key-Lock (Zeitdehner) an. Aus dem Spiegel (`AppState::keylock`) und nicht aus der
    /// Telemetrie: Der Callback meldet ihn nicht zurück. Ohne dieses Feld schaltet jeder
    /// Gerätewechsel Key-Lock still ab, während die Oberfläche weiter „an“ zeigt.
    pub keylock: bool,
    /// Angewendete virtuelle Datei-Uhr, nicht die Position innerhalb des Loops.
    pub slip: Option<f64>,
}

/// Bewahrt die ganze Anforderung, ohne Quellen- oder PCM-Besitz zu duplizieren.
fn wiederaufbau_wuensche(
    auf: &Momentaufnahme,
) -> [crate::audio::DeckWiederaufbauWunsch; MAX_KANAELE] {
    std::array::from_fn(|i| {
        let d = &auf.decks[i];
        crate::audio::DeckWiederaufbauWunsch {
            hat_track: d.track.is_some(),
            position: d.position,
            laeuft: d.laeuft,
            transport_nummer: d.transport_nummer,
            pitch: d.pitch,
            loop_an: d.loop_an,
            loop_naht_sanft: d.loop_naht_sanft,
            loop_von: d.loop_von,
            loop_bis: d.loop_bis,
            keylock: d.keylock,
            slip: d.slip,
        }
    })
}

/// Kopiert ausschließlich den offenen Sollbeleg und seinen eigenen Lesekanal.
/// Kein Audio-/Spiegelgriff darf das anschließende asynchrone Warten überleben.
fn offener_wiederaufbau(
    state: &AppState,
) -> Option<(
    crate::audio::WiederaufbauAnforderung,
    Arc<crate::audio::Telemetrie>,
)> {
    let griff = state.audio();
    let handle = griff.as_ref()?;
    Some((
        handle.wiederaufbau_offen()?,
        Arc::clone(handle.telemetrie()),
    ))
}

/// 16.384 Ringplätze / 32 Befehle je 10-ms-Block benötigen bereits 5,12 s. Ein
/// ausgefallener oder zu langsamer Callback bleibt nach 10 s ehrlich offen.
const WIEDERAUFBAU_FRIST: Duration = Duration::from_secs(10);

struct WiederaufbauUebernahme {
    alt: Option<crate::audio::AudioHandle>,
    schnitt_alt: super::state::SchnittSteuerung,
    hatte_vorher: bool,
    anzahl: usize,
    bestaetigung: Option<(
        crate::audio::WiederaufbauAnforderung,
        Arc<crate::audio::Telemetrie>,
    )>,
}

/// Unter der Audio-Spiegelfolge. `None` lässt beide Handles unverändert.
fn uebernehme_wiederaufbau(
    state: &AppState,
    neuer_handle: &mut Option<crate::audio::AudioHandle>,
    wandlungen: &ClipWandlungen,
) -> Result<Option<WiederaufbauUebernahme>, String> {
    if offener_wiederaufbau(state).is_some() {
        return Ok(None);
    }
    let vorher = momentaufnahme(state);
    let handle = neuer_handle
        .as_mut()
        .ok_or_else(|| "Neuer Audiostream wurde bereits übernommen".to_string())?;
    let (hatte_vorher, anzahl) = if let Some(auf) = &vorher {
        wandlungen.pruefe(auf, handle.abtastrate)?;
        let liste = befehle_mit_clipwandlung(auf, handle.abtastrate as f32, wandlungen);
        let anzahl = liste.len() + 1;
        handle.sende_wiederaufbau(wiederaufbau_wuensche(auf), liste)?;
        (true, anzahl)
    } else {
        (false, 0)
    };
    let bestaetigung = handle
        .wiederaufbau_offen()
        .map(|a| (a, Arc::clone(handle.telemetrie())));
    let (alt, schnitt_alt) = state.tausche_audio(
        neuer_handle
            .take()
            .expect("neuer Handle wird einmal übernommen"),
    );
    Ok(Some(WiederaufbauUebernahme {
        alt,
        schnitt_alt,
        hatte_vorher,
        anzahl,
        bestaetigung,
    }))
}

async fn warte_wiederaufbau(
    anforderung: crate::audio::WiederaufbauAnforderung,
    telemetrie: Arc<crate::audio::Telemetrie>,
    frist: Instant,
) -> Result<(), String> {
    loop {
        let angewendet = telemetrie.wiederaufbau_angewendet.load(Ordering::Acquire);
        if anforderung.bestaetigt(anforderung.stream_generation, angewendet) {
            return Ok(());
        }
        if Instant::now() >= frist {
            return Err(format!(
                "Wiederaufbau nicht als angewendet bestätigt: Stream {}, Bestätigung {}. Originalanforderung bleibt offen: {:?}",
                anforderung.stream_generation, angewendet, anforderung.decks
            ));
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Der Zustand eines Sequenzers, wie ihn der Wiederaufbau braucht.
///
/// Es gibt ihn je Adresse.
pub struct SeqInhalt {
    pub spielweisen: [super::state::SeqSpielstand; MAX_STIMMEN],
    pub kanalzug: super::state::SeqKanalzug,
    pub laeuft: bool,
    pub bpm: f64,
    pub note: u8,
    /// Swing und Humanize.
    ///
    /// Aus dem Spiegel und nicht aus der Telemetrie: Gesetzt hat sie der Steuer-Pfad,
    /// und der Callback meldet sie nicht zurück.
    pub groove: super::state::Groove,
    /// Aus dem Spiegel wie der Groove und aus demselben Grund: Der neue Sequenzer
    /// beginnt mit lauter Einsen und ohne Gruppe.
    pub choke: [u8; MAX_STIMMEN],
    /// Welcher Klang auf welcher Spur liegt.
    ///
    /// Aus demselben Grund wie `seq_choke`.
    pub klang: [crate::audio::Klangart; MAX_STIMMEN],
    /// Die Regler je Spur, aus demselben Grund wie der Klang.
    pub klang_param: [[f32; crate::audio::KLANG_PARAM_ZAHL]; MAX_STIMMEN],
    /// Aus der Telemetrie wie `seq_bpm`: Der Callback führt die Zahl.
    pub stimmen: u8,
    /// Welcher der acht Plätze bearbeitet wird.
    ///
    /// Aus der Telemetrie: Der Callback führt ihn. Er muss vor allem
    /// Schrittbezogenen gesetzt sein — `setze_schritt`, `setze_schritt_note`,
    /// `..._gate` und `..._velocity` schreiben alle nach `[self.bearbeitet]`.
    pub platz: u8,
    /// Das Muster aller acht Plaetze.
    pub muster_alle: [[[bool; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
    /// Die Tonhoehen aller Plaetze.
    pub noten_alle: [[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
    /// Die Notenlaengen aller Plaetze.
    pub gates_alle: [[u8; SCHRITTE]; crate::audio::SLOTS],
    /// Die Anschlagstaerken aller Plaetze.
    pub velocity_alle: [[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
    /// Die Wiederholungszahlen aller Plaetze.
    pub ratchet_alle: [[[u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
    /// Die Rampen aller Plaetze.
    pub automation_alle: [crate::audio::Automation; crate::audio::SLOTS],
    /// Wie viele Glieder die Kette hat; 0 heisst: keine Kette.
    ///
    /// Aus der Telemetrie wie der Platz, der Inhalt aus dem Spiegel —
    /// dieselbe Aufteilung, die auch der Statusbericht macht.
    pub ketten_laenge: u8,
    /// Die Kette selbst, je Glied `[platz, wiederholungen]`.
    pub kette: Vec<[u8; 2]>,
    /// Die Schrittnoten aller Stimmen im bearbeiteten Platz. Die Notenlängen der
    /// Schritte im bearbeiteten Platz. Die Anschlagstärken aller Stimmen im
    /// bearbeiteten Platz.
    pub clips: [Option<GeteilterTrack>; MAX_STIMMEN],
    /// `SeqBefehl::Klang` setzt eine Gerätestimme auf ihre Werkvorgaben.
    pub geraete: Vec<super::ws::seq_klangladen::Geraeteklang>,
    pub busse: Option<crate::projekt::seqmix::Busse>,
}

/// Der vollständige Stand, den der neue Stream übernehmen soll.
pub struct Momentaufnahme {
    pub(crate) effektfolgen: Vec<super::effektfolgen::Stand>,
    /// Der globale Sequenzer.
    pub seq: SeqInhalt,
    /// Die Sequenzer der Decks, die auf „Sequenzer" stehen.
    ///
    /// Eine Liste und kein Feld der Laenge sechzehn: Meist ist sie leer,
    /// und ein `SeqInhalt` traegt mehr als zwanzig Kilobyte.
    pub seq_decks: Vec<(DeckId, SeqInhalt)>,

    pub mischung: Mischung,
    /// Was jedes Deck fuehrt: seine Tonspur oder seinen Sequenzer.
    ///
    /// Ohne dieses Feld verschwaende ein Deck-Sequenzer beim Geraetewechsel still,
    /// waehrend die Oberflaeche ihn weiter zeigt.
    pub deck_inhalt: [crate::server::protocol::Deckinhalt; MAX_KANAELE],
    pub ton_an: bool,
    pub mono_vorschau: bool,
    /// Aus dem Spiegel wie der Groove: Gesetzt hat ihn der Steuer-Pfad, der Callback
    /// meldet ihn nicht zurück.
    pub effekt: super::protocol::EffektBericht,
    /// Die Insert-Slots der Kanaele.
    ///
    /// Aus dem Spiegel wie der Master-Slot, und aus demselben Grund: Der Callback
    /// fuehrt nur geglaettete Faktoren.
    pub kanal_effekte: [super::protocol::KanalEffektBericht; MAX_KANAELE],
    /// Das Mithören des Mikrofons: die zwei Wege (Anlage, Kopfhörer) und der Vorverstärker.
    ///
    /// Aus dem Spiegel (`AppState::mithoeren`) und nicht aus der Telemetrie: Gesetzt hat es der Steuer-Pfad
    /// (`setze_mithoeren`, `setze_mithoer_gain`), und der Callback meldet es nicht zurück. Der neue Mixer beginnt
    /// mit beiden Wegen aus und einem Vorverstärker auf null.
    pub mithoeren: super::state::Mithoerwunsch,
    pub decks: [DeckStand; MAX_KANAELE],
}

/// Die Sequenzer-Clips, auf die Rate des neuen Geraets gewandelt.
///
/// Je Original — der Zeiger, den der Spiegel (`seq_clip_tracks`) haelt — seine Fassung in der neuen Rate:
/// Mono, Geraeterate, dieselbe Wandlung wie beim Laden (`clip_fuer_geraet`). Ein Clip ohne Eintrag geht
/// unveraendert hinaus: das Original, linear gelesen (`basis` ungleich 1).
#[derive(Default)]
pub struct ClipWandlungen(Vec<(GeteilterTrack, GeteilterTrack)>);

impl ClipWandlungen {
    /// Keine Wandlung: [`befehle_mit_clipwandlung`] schickt jeden Clip unveraendert.
    pub fn leer() -> Self {
        Self::default()
    }

    /// Unter der Audio-Spiegelfolge unmittelbar vor dem Handletausch prüfen.
    /// Neu geladene Quellen nach dem await müssen ebenso für die echte Rate vorbereitet sein.
    fn pruefe(&self, auf: &Momentaufnahme, rate: u32) -> Result<(), String> {
        if !auf.effektfolgen.is_empty() && !(8_000..=192_000).contains(&rate) {
            return Err(
                "Liveeffektfolgen unterstützen 8 bis 192 kHz; Gerätewechsel unverändert abgelehnt"
                    .into(),
            );
        }
        for seq in std::iter::once(&auf.seq).chain(auf.seq_decks.iter().map(|(_, s)| s)) {
            for original in seq.clips.iter().flatten() {
                let vorbereitet = self
                    .0
                    .iter()
                    .find(|(basis, _)| Arc::ptr_eq(basis, original))
                    .map_or(original, |(_, neu)| neu);
                if !vorbereitet.sampler_passt_fuer_rate(rate) {
                    return Err("Gerätewechsel nicht übernommen: aktuelle Samplerquelle ist nicht für die neue Rate vorbereitet".into());
                }
            }
        }
        Ok(())
    }
    /// Die vorbereitete Fassung oder die bereits passend vorbereitete Originalquelle.
    fn fuer(&self, original: &GeteilterTrack) -> GeteilterTrack {
        self.0
            .iter()
            .find(|(vorlage, _)| Arc::ptr_eq(vorlage, original))
            .map_or_else(|| original.clone(), |(_, gewandelt)| gewandelt.clone())
    }
}

/// Wandelt die Clips aller Sequenzer auf `rate`.
///
/// Die Wandlung braucht Zeit und allokiert (rund 0,1 s fuer zwoelf MiB): Sie darf weder im Callback laufen
/// noch unter dem Schloss der Folge, in der der Stand abgelesen und der neue Stream bestueckt wird. Darum
/// steht sie davor, nach dem Bau des neuen Streams: Der alte spielt weiter, bis die Folge ihn ablaest.
pub async fn clips_fuer_rate(state: &Arc<AppState>, rate: u32) -> Result<ClipWandlungen, String> {
    clips_fuer_rate_binnen(state, rate, CLIP_WECHSEL_FRIST).await
}

/// Wie lange ein Neuaufbau hoechstens auf die Wandlungen der Clips wartet: Acht Clips zu je 0,1 s sind 0,8
/// s — drei Sekunden lassen dem Haushalt Luft und halten einen Wechsel trotzdem kurz.
const CLIP_WECHSEL_FRIST: std::time::Duration = std::time::Duration::from_secs(3);

/// [`clips_fuer_rate`] mit eigener Frist — fuer die Probe, die einen blockierten Haushalt nachstellt.
pub async fn clips_fuer_rate_binnen(
    state: &Arc<AppState>,
    rate: u32,
    frist: std::time::Duration,
) -> Result<ClipWandlungen, String> {
    if rate == 0 {
        return Err("Sampler-Gerätezielrate muss positiv sein".into());
    }
    static GENERATION: AtomicU64 = AtomicU64::new(1);
    let inhalte = state.deck_inhalte();
    let mut adressen = vec![Seqadresse::Global];
    adressen.extend(
        DeckId::alle()
            .into_iter()
            .filter(|d| inhalte[d.index()] == crate::server::protocol::Deckinhalt::Sequenzer)
            .map(Seqadresse::Deck),
    );
    let mut aufgaben = tokio::task::JoinSet::new();
    let mut wandlungen = Vec::new();
    for adresse in adressen {
        let tracks = state.seq(adresse).seq_clip_tracks();
        for original in tracks.into_iter().flatten() {
            if original.sampler_passt_fuer_rate(rate) {
                // Liest ein Gerät die Aufnahme, gilt ihre zerlegte Stimme genau für eine Rate.
                if original.schnipselgut().is_some_and(|g| !g.passt_zu(rate)) {
                    let neu = crate::audio::geraete::kokytos_gut::fuer_rate(
                        &original,
                        Arc::clone(&original),
                        rate as f32,
                        false,
                    );
                    wandlungen.push((original, neu));
                }
                continue;
            }
            let state = Arc::clone(state);
            let generation = GENERATION.fetch_add(1, Ordering::Relaxed);
            aufgaben.spawn(async move {
                let neu = super::sampler_broker::fuer_rate(
                    state.ressourcen(),
                    Arc::clone(&original),
                    rate,
                    Some(crate::ressourcen::Absicht {
                        bereich: format!(
                            "geraetewechsel-sampler-{}-{:p}",
                            adresse.index(),
                            Arc::as_ptr(&original)
                        ),
                        generation,
                    }),
                )
                .await
                .map_err(|e| e.to_string())?;
                let neu = crate::audio::geraete::kokytos_gut::fuer_rate(
                    &original,
                    neu,
                    rate as f32,
                    false,
                );
                Ok::<_, String>((original, neu))
            });
        }
    }
    let ergebnis = tokio::time::timeout(frist, async {
        while let Some(fertig) = aufgaben.join_next().await {
            let paar =
                fertig.map_err(|e| format!("Sampler-Neuaufbauworker gescheitert: {e}"))??;
            wandlungen.push(paar);
        }
        Ok::<_, String>(())
    })
    .await;
    match ergebnis {
        Ok(Ok(())) => Ok(ClipWandlungen(wandlungen)),
        Ok(Err(e)) => {
            aufgaben.abort_all();
            Err(format!("Gerätewechsel nicht übernommen: {e}"))
        }
        Err(_) => {
            aufgaben.abort_all();
            Err("Gerätewechsel nicht übernommen: Sampler-Neuaufbaufrist abgelaufen".into())
        }
    }
}

/// Liest den laufenden Stand ab.
///
/// Muss vor dem Ablösen aufgerufen werden: Danach ist die Telemetrie des
/// alten Streams eingefroren, und die Position wäre die des Ablösemoments —
/// oder Null.
pub fn momentaufnahme(state: &AppState) -> Option<Momentaufnahme> {
    let griff = state.audio();
    let handle = griff.as_ref()?;
    // Ein neuer Handle ist vor seiner echten FIFO-Endmarke kein neuer
    // angewendeter Nullstand. Auch andere Snapshotleser bekommen keinen Ersatz.
    if handle.wiederaufbau_offen().is_some() {
        return None;
    }
    let t = handle.telemetrie();

    let decks = DeckId::alle().map(|d| {
        let dt = &t.decks[d.index()];
        let angewendet = dt.transport_angewendet.load(Ordering::Acquire);
        let (wunsch, angefordert) = state.deck_laeuft_ziel_mit_nummer(d);
        DeckStand {
            track: state
                .deck_stream(d)
                .map(DeckWiederaufbauQuelle::Stream)
                .or_else(|| state.deck_track(d).map(DeckWiederaufbauQuelle::Resident)),
            position: dt.position.load(Ordering::Relaxed),
            laeuft: super::state::laeuft_aus_transport(
                wunsch,
                angefordert,
                angewendet,
                dt.laeuft.load(Ordering::Relaxed),
            ),
            transport_nummer: angefordert,
            // Der zuletzt erfolgreich eingereihte Wunsch gewinnt gegen ein
            // bis zu einen Callback altes Telemetriebild. So geht ein direkt
            // vor dem Geraetefehler angenommener Pitch nicht beim Neuaufbau
            // verloren.
            pitch: state.deck_pitch_ziel(d),
            loop_an: dt.loop_an.load(Ordering::Relaxed),
            loop_naht_sanft: dt.loop_naht_sanft.load(Ordering::Relaxed),
            loop_von: dt.loop_von.load(Ordering::Relaxed),
            loop_bis: dt.loop_bis.load(Ordering::Relaxed),
            keylock: state.keylock(d),
            slip: dt.slip_position(),
        }
    });

    let deck_inhalte = state.deck_inhalte();
    let global_seq = state.seq(Seqadresse::Global);
    // Die Presetkennung bleibt aussen vor: Sie steht im Spiegel, und den baut ein
    // Geraetewechsel nicht neu — nur die Engine darunter. Was hier mitgenommen wird,
    // ist der klingende Zustand.
    let (global_klang, global_klang_param, _) = global_seq.seq_klangstand();
    Some(Momentaufnahme {
        effektfolgen: state.effektfolgen.wiederaufbau(),
        mischung: state.mischung(),
        deck_inhalt: deck_inhalte,
        seq: SeqInhalt {
            spielweisen: state.seq(Seqadresse::Global).seq_spielweisen(),
            laeuft: t.seq_laeuft.load(Ordering::Relaxed),
            bpm: global_seq.seq_bpm(),
            note: global_seq.seq_note(),
            groove: state.seq(Seqadresse::Global).seq_groove(),
            choke: state.seq(Seqadresse::Global).seq_choke(),
            klang: global_klang,
            klang_param: global_klang_param,
            stimmen: global_seq.seq_stimmen(),
            // Platz und Kettenlänge aus dem Callback, der Ketteninhalt aus dem
            // Spiegel — dieselbe Aufteilung wie im Statusbericht.
            platz: t.seq_platz.load(Ordering::Relaxed).min(255) as u8,
            muster_alle: state.seq(Seqadresse::Global).seq_muster_alle(),
            noten_alle: state.seq(Seqadresse::Global).seq_noten_alle_plaetze(),
            gates_alle: state.seq(Seqadresse::Global).seq_gates_alle(),
            velocity_alle: state.seq(Seqadresse::Global).seq_velocity_alle(),
            ratchet_alle: state.seq(Seqadresse::Global).seq_ratchets_alle(),
            automation_alle: state.seq(Seqadresse::Global).seq_automation_alle(),
            ketten_laenge: t.seq_ketten_laenge.load(Ordering::Relaxed).min(255) as u8,
            kette: state.seq(Seqadresse::Global).seq_kette(),
            clips: state.seq(Seqadresse::Global).seq_clip_tracks(),
            geraete: state.geraete_folger.geladen(Seqadresse::Global.index()),
            busse: state.geraete_folger.busse(Seqadresse::Global.index()),
            kanalzug: super::state::SeqKanalzug::aus_mischung(&state.mischung()),
        },
        // Nur die Decks, die wirklich auf „Sequenzer" stehen.
        //
        // Ihr Zustand kommt vollstaendig aus dem Spiegel: Telemetrie gibt es einmal, nicht
        // siebzehnmal.
        seq_decks: DeckId::alle()
            .into_iter()
            .filter(|d| deck_inhalte[d.index()] == crate::server::protocol::Deckinhalt::Sequenzer)
            .map(|d| {
                let sp = state.seq(Seqadresse::Deck(d));
                let (klang, klang_param, _) = sp.seq_klangstand();
                (
                    d,
                    SeqInhalt {
                        spielweisen: sp.seq_spielweisen(),
                        laeuft: false,
                        bpm: sp.seq_bpm(),
                        note: sp.seq_note(),
                        groove: sp.seq_groove(),
                        choke: sp.seq_choke(),
                        klang,
                        klang_param,
                        stimmen: sp.seq_stimmen(),
                        platz: sp.seq_platz().min(255) as u8,
                        muster_alle: sp.seq_muster_alle(),
                        noten_alle: sp.seq_noten_alle_plaetze(),
                        gates_alle: sp.seq_gates_alle(),
                        velocity_alle: sp.seq_velocity_alle(),
                        ratchet_alle: sp.seq_ratchets_alle(),
                        automation_alle: sp.seq_automation_alle(),
                        ketten_laenge: sp.seq_ketten_laenge(),
                        kette: sp.seq_kette(),
                        clips: sp.seq_clip_tracks(),
                        geraete: state.geraete_folger.geladen(Seqadresse::Deck(d).index()),
                        busse: state.geraete_folger.busse(Seqadresse::Deck(d).index()),
                        kanalzug: sp.seq_kanalzug(),
                    },
                )
            })
            .collect(),
        ton_an: t.ton_an.load(Ordering::Relaxed),
        mono_vorschau: state.mischung().mono_vorschau,
        effekt: state.effekt(),
        kanal_effekte: state.kanal_effekte(),
        mithoeren: state.mithoeren(),
        decks,
    })
}

/// Macht aus dem abgelesenen Stand die Befehlsfolge für den neuen Stream.
///
/// Rein und ohne Seiteneffekte, damit sie sich ohne Soundkarte prüfen lässt. Die
/// Reihenfolge ist nicht beliebig: Ein Deck muss geladen sein, bevor Position,
/// Tempo und Schleife etwas bedeuten — und es spielt erst zuletzt an.
fn platz_ist_leer(s: &SeqInhalt, platz: usize) -> bool {
    s.muster_alle[platz]
        .iter()
        .all(|reihe| reihe.iter().all(|an| !*an))
        && s.noten_alle[platz]
            .iter()
            .all(|reihe| reihe.iter().all(|n| *n == 36))
        && s.gates_alle[platz].iter().all(|g| *g == 1)
        && s.velocity_alle[platz]
            .iter()
            .all(|reihe| reihe.iter().all(|v| *v == crate::audio::VELOCITY_VORGABE))
        && s.ratchet_alle[platz]
            .iter()
            .all(|reihe| reihe.iter().all(|r| *r == crate::audio::RATCHET_VORGABE))
        && !s.automation_alle[platz].an
}

/// Der Inhalt eines Platzes.
///
/// Gerufen, nachdem `SeqPlatz` für diesen Platz im Ring liegt — alles
/// hierin schreibt nach `[self.bearbeitet]`.
fn platzbefehle(s: &SeqInhalt, platz: usize, adresse: Seqadresse, liste: &mut Vec<AudioBefehl>) {
    // Notenlängen: Sie hängen am Schritt, nicht an der Stimme.
    for (schritt, gate) in s.gates_alle[platz].iter().enumerate() {
        liste.seq_an(adresse, SeqBefehl::SchrittGate(schritt as u8, *gate));
    }
    for stimme in Stimme::alle_bis(spuren_danach(s)) {
        // Ab der siebzehnten Spur kompakt: vier bis sechs Befehle je Spur und Platz
        // statt bis zu 64.
        if stimme.index() >= crate::audio::ALT_SPURBREITE {
            kompakte_spur(s, platz, stimme, adresse, liste);
            continue;
        }
        // Schrittnoten und Anschlagstärken — vollständig, nicht nur für gesetzte
        // Schritte. Ein Wert auf einem noch leeren Schritt ist nicht bedeutungslos: Die
        // Oberfläche zeigt ihn, und wer den Schritt später einschaltet, hört dann die Note
        // aus der Anzeige.
        for (schritt, note) in s.noten_alle[platz][stimme.index()].iter().enumerate() {
            liste.seq_an(
                adresse,
                SeqBefehl::SchrittNote(stimme, schritt as u8, *note),
            );
        }
        for (schritt, wert) in s.velocity_alle[platz][stimme.index()].iter().enumerate() {
            liste.seq_an(
                adresse,
                SeqBefehl::SchrittVelocity(stimme, schritt as u8, *wert),
            );
        }
        // Nur die gesetzten Schritte: Der neue Sequenzer beginnt leer, und
        // vierundsechzig Befehle für ein Muster mit drei Schlägen wären
        // Ballast im Ringbuffer.
        for (schritt, an) in s.muster_alle[platz][stimme.index()].iter().enumerate() {
            if *an {
                liste.seq_an(adresse, SeqBefehl::Schritt(stimme, schritt as u8, true));
            }
        }
        // Ratchets — und nur, was von der Vorgabe abweicht.
        for (schritt, anzahl) in s.ratchet_alle[platz][stimme.index()].iter().enumerate() {
            if *anzahl > crate::audio::RATCHET_VORGABE {
                liste.seq_an(
                    adresse,
                    SeqBefehl::SchrittRatchet(stimme, schritt as u8, *anzahl),
                );
            }
        }
    }
    // Die Rampe dieses Platzes.
    let a = s.automation_alle[platz];
    if a.an {
        liste.seq_an(adresse, SeqBefehl::AutomationSetzen(a));
    }
}

/// Eine Spur ab der siebzehnten im Wiederaufbau: Tonhöhen und Anschlagstärken
/// vollständig in je zwei Achterblöcken (dieselbe Regel wie beim Einzelweg — ein
/// Wert auf einem leeren Schritt ist nicht bedeutungslos), die Schritte als eine
/// Maske und die Ratschen als ein Wort, beide nur, wenn sie von der Vorgabe des
/// frischen Sequenzers abweichen.
fn kompakte_spur(
    s: &SeqInhalt,
    platz: usize,
    stimme: Stimme,
    adresse: Seqadresse,
    liste: &mut Vec<AudioBefehl>,
) {
    let i = stimme.index();
    for ab in [0usize, 8] {
        let mut noten = [0u8; 8];
        noten.copy_from_slice(&s.noten_alle[platz][i][ab..ab + 8]);
        liste.seq_an(adresse, SeqBefehl::NotenAcht(stimme, ab as u8, noten));
        let mut werte = [0u8; 8];
        werte.copy_from_slice(&s.velocity_alle[platz][i][ab..ab + 8]);
        liste.seq_an(adresse, SeqBefehl::VelocityAcht(stimme, ab as u8, werte));
    }
    let schritte = s.muster_alle[platz][i]
        .iter()
        .enumerate()
        .filter(|(_, an)| **an)
        .fold(0u16, |bits, (schritt, _)| bits | (1 << schritt));
    if schritte != 0 {
        liste.seq_an(adresse, SeqBefehl::SchrittReihe(stimme, schritte));
    }
    let ratschen =
        s.ratchet_alle[platz][i]
            .iter()
            .enumerate()
            .fold(0u32, |bits, (schritt, anzahl)| {
                let wert = (*anzahl).clamp(1, crate::audio::RATCHET_MAX) - 1;
                bits | (u32::from(wert) << (2 * schritt))
            });
    if ratschen != 0 {
        liste.seq_an(adresse, SeqBefehl::RatchetReihe(stimme, ratschen));
    }
}

/// Die Befehle fuer den neuen Ring ohne gewandelte Clips. Der Geraetewechsel ruft
/// [`befehle_mit_clipwandlung`]. Diese Fassung brauchen die Tests und der Mastermix des Exports: Er liest
/// daraus nur den Master-Weg, die Clips sind ihm gleich.
pub fn befehle(auf: &Momentaufnahme, abtastrate: f32) -> Vec<AudioBefehl> {
    befehle_mit_clipwandlung(auf, abtastrate, &ClipWandlungen::leer())
}

/// Die Befehle fuer den neuen Ring, mit den Sequenzer-Clips in der Rate des neuen Geraets: Wo `wandlungen`
/// zum Clip der Momentaufnahme eine gewandelte Fassung hat, geht sie in den Ring, sonst das Original.
pub fn befehle_mit_clipwandlung(
    auf: &Momentaufnahme,
    abtastrate: f32,
    wandlungen: &ClipWandlungen,
) -> Vec<AudioBefehl> {
    let mut liste = Vec::new();
    mischungsbefehle(auf, &mut liste);
    sequenzerbefehle(
        &auf.seq,
        Seqadresse::Global,
        Some(&auf.mischung),
        wandlungen,
        abtastrate as u32,
        &mut liste,
    );
    deckinhaltsbefehle(auf, abtastrate, &mut liste);
    // Erst der Kasten, dann sein Inhalt. `deckinhaltsbefehle` legt den Sequenzer
    // eines Decks an; sein Muster darf erst danach in den Ring, sonst traefe es einen,
    // den es noch nicht gibt — und der Callback verwuerfe es, sichtbar und ohne Not.
    for (deck, s) in &auf.seq_decks {
        sequenzerbefehle(
            s,
            Seqadresse::Deck(*deck),
            None,
            wandlungen,
            abtastrate as u32,
            &mut liste,
        );
    }
    // Die Zustände werden vor dem Callback für die neue Rate gebaut.
    // Die Momentaufnahme stammt ausschließlich aus bereits validierten Folgen.
    for folge in &auf.effektfolgen {
        if let Ok(befehl) = folge.befehl(abtastrate as u32) {
            liste.push(befehl);
        }
    }
    for deck in DeckId::alle() {
        deckbefehle(deck, &auf.decks[deck.index()], &mut liste);
        if auf.decks[deck.index()].transport_nummer != 0 {
            liste.push(AudioBefehl::DeckTransportMarke(
                deck,
                auf.decks[deck.index()].transport_nummer,
            ));
        }
    }
    liste
}

/// Baut die Sequenzer der Decks neu auf, die auf „Sequenzer" stehen.
///
/// Mit der Rate des neuen Geraets, nicht mit der alten: Ein Sequenzer
/// traegt seine Abtastrate in jedem Filter und jeder Huellkurve, und es gibt
/// keinen Weg, sie ihm nachtraeglich zu geben. Deshalb nimmt [`befehle`] sie
/// als Argument, statt sie aus der Momentaufnahme zu lesen — die stammt vom
/// alten Stream.
fn deckinhaltsbefehle(auf: &Momentaufnahme, abtastrate: f32, liste: &mut Vec<AudioBefehl>) {
    for deck in DeckId::alle() {
        if auf.deck_inhalt[deck.index()] == crate::server::protocol::Deckinhalt::Sequenzer {
            liste.push(AudioBefehl::SeqDeckSetzen(
                deck,
                Some(Box::new(crate::audio::Sequenzer::neu(abtastrate))),
            ));
        }
    }
}

/// Mixer, Trim, EQ, Filter, Cue und Testton.
/// Vollständige Masterbefehle aus dem akzeptierten kleinen Pultspiegel; kein Track-/Spurspeicherbau.
pub(crate) fn masterbefehle(
    m: &super::protocol::Mischung,
    effekt: &super::protocol::EffektBericht,
) -> Vec<AudioBefehl> {
    let mut liste = Vec::with_capacity(8);
    for (band, wert) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
        .into_iter()
        .zip(m.master_eq)
    {
        let gain = dsp::knopf_zu_gain(
            wert,
            m.master_isolator,
            crate::audio::master::MASTER_BOOST_DB,
            dsp::MIN_EQ_DB,
        );
        liste.push(AudioBefehl::MasterEqGain(band, gain));
    }
    // Und der Master-Filter — Art und Stellung in einem Befehl.
    liste.push(AudioBefehl::MasterFilter(
        m.master_filter_typ.into(),
        m.master_filter,
        m.master_guete,
    ));
    // Und die Limiter-Stufe. Der neue Stream beginnt bei 0.
    liste.push(AudioBefehl::LimiterSetzen(m.limiter));
    liste.push(AudioBefehl::MasterAusgang(
        m.master_modus,
        dsp::db_zu_linear(m.master_drive_db),
        m.master_qualitaet,
    ));
    // Und der Effekt-Slot am Master — aus demselben Grund wie alles darüber. Die
    // Umrechnung von Beats und Tempo in Zeit und Rückkopplung liegt bei
    // `EffektBericht::zu_befehl`, damit sie nicht zweimal im Baum steht.
    liste.push(effekt.zu_befehl());
    liste.push(AudioBefehl::MasterGainDb(m.master_gain_db));
    liste
}

fn mischungsbefehle(auf: &Momentaufnahme, liste: &mut Vec<AudioBefehl>) {
    let m = &auf.mischung;
    // Zuerst die Kanalzahl — dieselbe Regel wie bei `SeqStimmenZahl` im Sequenzer
    // darunter und aus demselben Grund: Alles Weitere wird je Kanal gesetzt, und was
    // die neue Maschine noch nicht führt, bekommt davon nichts zu sehen.
    liste.push(AudioBefehl::KanaeleSetzen(m.aktive_kanaele));
    for deck in DeckId::alle() {
        let i = deck.index();
        // Der PFL-Schalter gehört mit — aus demselben Grund wie Trim und Filterart
        // darunter: Der neue Stream beginnt bei „aus", während die Oberfläche weiter einen
        // gedrückten Knopf zeigt. Geschickt wird er nur, wenn er AN ist: Sechzehn Befehle
        // für „alles aus" wären Ballast im Ringbuffer.
        if m.pfl[i] {
            liste.push(AudioBefehl::Pfl(deck, true));
        }
        // Auf welcher Crossfader-Seite der Kanal liegt.
        //
        // Der frische Mixer legt Kanal 0 auf A, Kanal 1 auf B und alles Weitere auf
        // „durch" (`engine.rs`, `xfade_seite: from_fn`).
        liste.push(AudioBefehl::XfadeSeite(deck, m.xfade_seite[i]));
        // Der Kanalfader.
        liste.push(AudioBefehl::DeckGainDb(deck, m.deck_gain_db[i]));
        // Der Trim gehört genauso mit — aus demselben Grund wie die Stimmenpegel weiter
        // unten: Der neue Stream beginnt bei 1,0 und weiss nichts von dem, was der alte
        // wusste.
        liste.push(AudioBefehl::DeckTrimDb(deck, m.deck_trim_db[i]));
        // Und der Effekt-Send, aus genau demselben Grund: Der neue Stream beginnt bei 1,0.
        liste.push(AudioBefehl::DeckSendGain(deck, m.deck_send[i]));
        // Dieselbe Umrechnung wie in `SetEq`: die Kurve gehört in den Steuer-Pfad, nicht
        // in den Callback. Und dieselbe Kennlinie wie dort.
        liste.push(AudioBefehl::DeckEqTrennung(
            deck,
            m.eq_trennung[i][0],
            m.eq_trennung[i][1],
        ));
        for (band, wert) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
            .into_iter()
            .zip(m.eq[i])
        {
            let gain = dsp::knopf_zu_gain(wert, m.isolator[i], m.boost_db[i], m.cut_db[i]);
            liste.push(AudioBefehl::DeckEqGain(deck, band, gain));
        }
        // Erst die Art, dann die Stellung: So deutet der frische Filter die Reglerstellung
        // gleich richtig, statt sie zweimal zu deuten.
        liste.push(AudioBefehl::DeckFilterTyp(deck, m.filter_typ[i].into()));
        liste.push(AudioBefehl::DeckFilter(deck, m.filter[i], m.guete[i]));
    }

    // Der Master-Isolator — aus demselben Grund wie der Trim darüber: Der neue Stream
    // beginnt neutral und weiss nichts von dem, was der alte wusste.
    liste.extend(masterbefehle(m, &auf.effekt));
    // Und die Insert-Slots der Kanaele — dieselbe Rechnung wie `setKanalEffekt`, aus
    // derselben Funktion.
    //
    // Unbedingt geschickt, auch fuer umgangene Slots: Der frische
    // Mixer steht zwar ebenfalls auf "umgangen", aber diese Vorgabe ein
    // zweites Mal vorauszusetzen hiesse, sie an zwei Stellen zu pflegen.
    for deck in DeckId::alle() {
        liste.push(auf.kanal_effekte[deck.index()].zu_befehl(deck));
    }
    // Und die Zuweisung des Sequenzers — aus demselben Grund wie alles darüber: Der
    // neue Mixer beginnt auf `None`.
    //
    // `and_then` und kein `unwrap`: Ein Index aus einer Mischung, die einen
    // abgeschalteten Kanal nennt, ergibt `None` — der Beat fällt auf die
    // Summe, statt einen Kanal zu suchen, den es nicht gibt.
    liste.seq(SeqBefehl::Ziel(
        m.seq_ziel.and_then(crate::deck::DeckId::neu),
    ));

    // Der Crossfader — mit seiner Form, nicht nur mit seiner Kurve.
    //
    // Dieselbe Funktion wie in `SetCrossfader` und aus demselben Grund wie bei Cue und
    // Booth.
    let form = super::protocol::xfade_form(m.kurve, m.kurve_wert, m.cut_in, m.hamster);
    let (a, b) = dsp::gains_form(m.crossfader, form);
    liste.push(AudioBefehl::Crossfader { a, b });
    // Cue/Master und Kopfhörerpegel. Dieselbe Umrechnung wie in `SetCuePegel` und aus
    // derselben Funktion.
    liste.push(AudioBefehl::CueMix(m.cue_mix));
    liste.push(AudioBefehl::CuePegel(dsp::db_zu_linear(m.cue_pegel_db)));
    // Und der Booth-Pegel — aus derselben Funktion und aus demselben Grund.
    liste.push(AudioBefehl::BoothPegel(dsp::db_zu_linear(m.booth_pegel_db)));
    mithoerbefehle(auf, liste);
    liste.push(AudioBefehl::TestFrequenz(m.test_hz));
    liste.push(AudioBefehl::TestGainDb(m.test_gain_db));
    liste.push(AudioBefehl::TestTon(auf.ton_an));
    liste.push(AudioBefehl::MonoVorschau(auf.mono_vorschau));
    liste.push(AudioBefehl::Satt(m.satt));
}

/// Das Mithören des Mikrofons: Vorverstärker und Wege.
///
/// Der Vorverstärker zuerst, dann die Wege — wie `setze_mithoeren` den Eingang vor dem Mixer schaltet: Wer
/// hören will, hört gleich mit dem Pegel, den die Oberfläche zeigt. Dieselbe Umrechnung wie in
/// `setze_mithoer_gain`.
fn mithoerbefehle(auf: &Momentaufnahme, liste: &mut Vec<AudioBefehl>) {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("mikro_vergessen") {
        return;
    }
    liste.push(AudioBefehl::MikroGain(dsp::db_zu_linear(auf.mithoeren.db)));
    liste.push(AudioBefehl::MikroWege {
        anlage: auf.mithoeren.anlage,
        kopfhoerer: auf.mithoeren.kopfhoerer,
    });
}

/// Muster, Tempo, Note, Pegel.
fn sequenzerbefehle(
    s: &SeqInhalt,
    adresse: Seqadresse,
    mischung: Option<&Mischung>,
    wandlungen: &ClipWandlungen,
    rate: u32,
    liste: &mut Vec<AudioBefehl>,
) {
    // Zuerst die Stimmenzahl: Alles Weitere wird je Stimme gesetzt, und eine Stimme,
    // die die neue Maschine noch nicht führt, bliebe still. Nach einem Geraetewechsel
    // ist der Sequenzer frisch gebaut und haelt [`crate::audio::STARTSPUREN`] Spuren.
    if usize::from(s.stimmen) > crate::audio::STARTSPUREN {
        liste.seq_an(
            adresse,
            SeqBefehl::Spurspeicher(
                Box::new(crate::audio::Spurspeicher::roh(usize::from(s.stimmen))),
                s.stimmen,
            ),
        );
    } else {
        liste.seq_an(adresse, SeqBefehl::StimmenZahl(s.stimmen));
    }
    // Der globale nutzt den Pultspiegel, jeder Decksampler seinen eigenen Stimmenblock.
    let deck_mischung = s.kanalzug.mischung();
    let m = mischung.unwrap_or(&deck_mischung);
    {
        if adresse == Seqadresse::Global {
            liste.seq_an(adresse, SeqBefehl::GainDb(m.seq_gain_db));
        }
        // Die vier Stimmenpegel.
        //
        // Dieselbe Umrechnung wie bei `seqStimmeGain`, und aus derselben Funktion.
        for stimme in Stimme::alle_bis(spuren_danach(s)) {
            let db = m.seq_stimme_gain_db[stimme.index()];
            liste.seq_an(
                adresse,
                SeqBefehl::StimmeGain(stimme, crate::audio::stimme_faktor(db)),
            );
            // Und der Kanalzug derselben Stimme, aus genau dem Grund eine Zeile darueber: Der
            // neue Stream beginnt neutral und weiss nichts von dem, was der alte wusste.
            //
            // Geschickt wird nur, was von der Vorgabe abweicht — dieselbe Sparsamkeit wie bei
            // Ratchets und Choke.
            let i = stimme.index();
            for (band, wert) in [dsp::Band::Tief, dsp::Band::Mitte, dsp::Band::Hoch]
                .into_iter()
                .zip(m.seq_stimme_eq[i])
            {
                // Dieselbe Kennlinie und dieselben Grenzen wie in `SeqVoiceEq`.
                let gain = dsp::knopf_zu_gain(
                    wert,
                    m.seq_stimme_isolator[i],
                    dsp::MAX_BOOST_DB,
                    dsp::MIN_EQ_DB,
                );
                if gain != 1.0 {
                    liste.seq_an(adresse, SeqBefehl::StimmeEq(stimme, band, gain));
                }
            }
            if m.seq_stimme_filter_typ[i] != super::protocol::Filterwahl::Sweep {
                liste.seq_an(
                    adresse,
                    SeqBefehl::StimmeFilterTyp(stimme, m.seq_stimme_filter_typ[i].into()),
                );
            }
            if m.seq_stimme_filter[i] != 0.0 || m.seq_stimme_guete[i] != dsp::Q_NEUTRAL {
                liste.seq_an(
                    adresse,
                    SeqBefehl::StimmeFilter(stimme, m.seq_stimme_filter[i], m.seq_stimme_guete[i]),
                );
            }
        }
        // ── Das Effektpaar der Stimmen
        //
        // Geschickt wird nur, was von der Vorgabe abweicht — dieselbe
        // Sparsamkeit wie beim Kanalzug darueber. Und nur, wenn wirklich ein
        // Send offen ist: Ohne Send wird das Paar ohnehin umgangen, und sein
        // Geraet zu stellen waere Ballast im Ring.
        if m.seq_stimme_send.iter().any(|s| *s > 0.0) {
            liste.push(super::protocol::seq_fx_befehl(
                adresse,
                m.seq_fx_typ,
                m.seq_fx_beats,
                m.seq_fx_laenge,
                m.seq_fx_daempfung,
                s.bpm,
            ));
            for stimme in Stimme::alle_bis(spuren_danach(s)) {
                let send = m.seq_stimme_send[stimme.index()];
                if send > 0.0 {
                    liste.seq_an(adresse, SeqBefehl::StimmeSend(stimme, send));
                }
            }
        }
        // Die Tonhöhe der Clips, aus demselben Grund wie die Stimmenpegel oben: Der neue
        // Sequenzer beginnt in der Originallage und wüsste sonst nichts von einem
        // gestimmten Sample, während der Statusbericht weiter die eingestellte Zahl
        // nennte. Geschickt wird nur, was von der Vorgabe abweicht.
        for stimme in Stimme::alle_bis(spuren_danach(s)) {
            let halbtoene = m.seq_clip_tonhoehe[stimme.index()];
            if halbtoene != 0.0 {
                liste.seq_an(adresse, SeqBefehl::ClipTonhoehe(stimme, halbtoene));
            }
        }
    }
    liste.seq_an(adresse, SeqBefehl::Bpm(s.bpm));
    // Swing und Humanize — aus demselben Grund wie die Stimmenpegel: Der neue
    // Sequenzer beginnt gerade und still.
    liste.seq_an(adresse, SeqBefehl::Swing(s.groove.swing_faktor()));
    liste.seq_an(
        adresse,
        SeqBefehl::Humanize(s.groove.humanize_ms, s.groove.humanize_velocity),
    );
    // Der Notenregler gehoert dem globalen: Er setzt alle Bass-Schritte auf einen
    // Wert, und die Tonhoehen eines Deck-Sequenzers stehen ohnehin je Schritt in
    // `platzbefehle`. Ein `Note` davor waere ein Befehl, den der naechste
    // ueberschreibt.
    if mischung.is_some() {
        liste.seq_an(adresse, SeqBefehl::Note(s.note));
    }

    // ── Die Kette
    //
    // Die Platzschleife weiter unten setzt den Platz vor jedem Inhalt und schliesst
    // mit dem bearbeiteten ab.
    //
    // Erst der Inhalt der Kette, dann ihre Länge: So läuft sie nie kurz
    // über Glieder, die noch nicht dastehen.
    for (index, glied) in s.kette.iter().enumerate() {
        liste.seq_an(
            adresse,
            SeqBefehl::Kettenglied(index as u8, glied[0], glied[1]),
        );
    }
    liste.seq_an(adresse, SeqBefehl::KettenLaenge(s.ketten_laenge));

    // ── Der Inhalt aller acht Plaetze
    //
    // Ein leerer Platz kostet nichts. Der neue Sequenzer beginnt ohnehin auf der
    // Vorgabe; wer nie einen zweiten Platz angefasst hat, schickt weiterhin genau
    // einen.
    for platz in 0..crate::audio::SLOTS {
        if platz_ist_leer(s, platz) {
            continue;
        }
        // Der Platz zuerst, dann sein Inhalt - `setze_schritt` und die
        // Geschwister schreiben nach `[self.bearbeitet]`.
        liste.seq_an(adresse, SeqBefehl::Platz(platz as u8));
        platzbefehle(s, platz, adresse, liste);
    }
    // Und zuletzt zurueck auf den, der bearbeitet wird. Ohne diese Zeile
    // staende die Oberflaeche auf Platz 5 und schriebe nach Platz 8.
    liste.seq_an(adresse, SeqBefehl::Platz(s.platz));

    for stimme in Stimme::alle_bis(spuren_danach(s)) {
        // Schrittnoten und Anschlagstärken — vollständig, nicht nur für gesetzte
        // Schritte und nicht nur, was von der Vorgabe abweicht.
        //
        // Beides wäre hier falsch.
        let gruppe = s.choke[stimme.index()];
        let spiel = s.spielweisen[stimme.index()];
        if spiel.modus != super::protocol::Spielweise::Poly {
            liste.seq_an(adresse, SeqBefehl::Spielweise(stimme, spiel.zu_modus(rate)));
        }
        if spiel.sustain {
            liste.seq_an(adresse, SeqBefehl::Sustain(stimme, true));
        }
        if gruppe != 0 {
            liste.seq_an(adresse, SeqBefehl::Choke(stimme, gruppe));
        }
        // Nur, was von der Vorgabe abweicht - wie bei der Choke-Gruppe darueber: Ein
        // frischer Sequenzer traegt sie ohnehin, und ein Befehl, der nichts aendert, ist
        // einer zu viel im Ring.
        let art = s.klang[stimme.index()];
        if art != crate::audio::Klangart::vorgabe(stimme.index()) {
            liste.seq_an(adresse, SeqBefehl::Klang(stimme, art));
        }
        // Die Regler danach, und wieder nur, was abweicht. Die Reihenfolge ist wesentlich.
        for p in crate::audio::KlangParam::ALLE {
            let w = s.klang_param[stimme.index()][p.index()];
            if (w - p.vorgabe()).abs() > 1e-6 {
                liste.seq_an(adresse, SeqBefehl::KlangParam(stimme, p, w));
            }
        }
    }

    // Die Gerätestimmen: `Klang` hat sie eben auf ihre Werkvorgaben gesetzt. Werte,
    // Pegel und Saat kommen aus dem Vergleichsstand des Folgers — dieselben Sätze wie
    // beim Klangladen, und wie dort hinter den Klangbefehlen: Ein Satz schaltet
    // keinen Klang um.
    for satz in super::ws::seq_klangladen::saetze_aus(
        s.geraete
            .iter()
            .filter(|k| {
                s.klang.get(k.eintrag.stimme.index())
                    == Some(&crate::audio::Klangart::Geraet(k.eintrag.art))
            })
            .map(|k| (k.geraet.as_deref(), k.eintrag)),
    ) {
        liste.seq_an(adresse, SeqBefehl::GeraetSatz(Box::new(satz)));
    }

    // Die Busse des zuletzt geladenen Projekts: Effektpaar, Send A, Pan und Mix, dieselben Befehle wie beim Klangladen
    // und wie dort hinter den Gerätesätzen. Ohne Klangladen gibt es keine, und der frische Sequenzer steht auf „alles
    // aus“.
    if let Some(busse) = &s.busse {
        for befehl in busse.seq_befehle(s.bpm) {
            liste.seq_an(adresse, befehl);
        }
    }

    // Die Rampe über dem Muster. Ein Befehl, immer — sie trägt ihren eigenen Schalter
    // (`an`), und die Vorgabe ist „aus".

    // ── Die aufgelegten Clips
    //
    // Zuletzt und ohne Dekodieren. Der Puffer liegt als `Arc` im Spiegel
    // (`AppState::seq_clip_tracks`), genau wie der Track eines Decks; hier wird er
    // geklont, nicht von der Platte geholt.
    for stimme in Stimme::alle_bis(spuren_danach(s)) {
        if let Some(puffer) = &s.clips[stimme.index()] {
            liste.seq_an(
                adresse,
                SeqBefehl::Clip(stimme, Some(wandlungen.fuer(puffer))),
            );
        }
    }

    if s.laeuft {
        liste.seq_an(adresse, SeqBefehl::Start);
    }
}

/// Track, Position, Tempo, Schleife — und zuletzt das Anspielen.
fn deckbefehle(deck: DeckId, stand: &DeckStand, liste: &mut Vec<AudioBefehl>) {
    let Some(track) = stand.track.as_ref() else {
        return;
    };
    match track {
        DeckWiederaufbauQuelle::Resident(track) => {
            liste.push(AudioBefehl::DeckLade(deck, track.clone()));
        }
        DeckWiederaufbauQuelle::Stream(stream) => {
            liste.push(AudioBefehl::DeckStreamLade(
                deck,
                super::deck_stream::momentaufnahme(stream),
            ));
        }
    }
    // Key-Lock vor dem Pitch: Der frische Mixer startet mit Key-Lock aus, und der Dehner
    // rechnet seine Dehnung `1 / pitch` erst, wenn er eingeschaltet ist.
    if stand.keylock {
        liste.push(AudioBefehl::DeckKeylock(deck, true));
    }
    liste.push(AudioBefehl::DeckPitch(deck, stand.pitch));
    liste.push(AudioBefehl::DeckSuche(deck, stand.position));
    if stand.loop_an {
        liste.push(AudioBefehl::DeckLoop(deck, stand.loop_von, stand.loop_bis));
    }
    if stand.loop_naht_sanft {
        liste.push(AudioBefehl::DeckLoopNaht(deck, true));
    }
    if let Some(frame) = stand.slip {
        liste.push(AudioBefehl::DeckSlip(deck, true));
        liste.push(AudioBefehl::DeckSlipPosition(deck, frame));
    }
    // Zuletzt: Erst wenn Position und Schleife stehen, darf der Ton laufen.
    if stand.laeuft {
        liste.push(AudioBefehl::DeckPlay(deck));
    }
}

/// Wechselt das Ausgabegerät, ohne die Engine neu zu starten.
///
/// `wunsch` ist der Gerätename, `None` bedeutet Standardgerät. Gibt den Namen
/// des jetzt laufenden Geräts zurück.
pub async fn wechsle(
    state: &Arc<AppState>,
    wunsch: Option<String>,
) -> Result<GeraetewechselErgebnis, String> {
    let gespeichert = crate::einstellungen::lade();
    let gespeicherter_wunsch = wunsch.is_some() && wunsch == gespeichert.ausgabegeraet;
    // Kopfhörer- und Booth-Wahl bauen den Hauptausgang nur mit. Springt gerade ein anderes Gerät für das gewählte ein,
    // bleibt der Ton dort; das fehlende zu verlangen hieße, die Wahl abzulehnen.
    if gespeicherter_wunsch && let Some(fehlt) = state.neuaufbau_bericht().wunsch_fehlt {
        return auf_ersatz(state, fehlt).await;
    }
    let endpunkt = if gespeicherter_wunsch {
        gespeichert.ausgabegeraet_id
    } else {
        None
    };
    wechsle_mit_id(state, wunsch, endpunkt).await
}

/// Ergebnis genau dieses Aufbaus; nicht aus einem später ersetzten Griff gelesen.
pub struct GeraetewechselErgebnis {
    pub name: String,
    pub endpunkt_id: Option<String>,
    pub wunsch_erfuellt: bool,
    pub cue: BuswahlErgebnis,
    pub booth: BuswahlErgebnis,
}

pub struct BuswahlErgebnis {
    pub name: Option<String>,
    pub endpunkt_id: Option<String>,
    pub fehler: Option<String>,
}

impl BuswahlErgebnis {
    fn aus(bus: &crate::audio::Busgriff) -> Self {
        Self {
            name: bus.geraet.clone(),
            endpunkt_id: bus.geraet_id().map(str::to_string),
            fehler: bus.fehler.clone(),
        }
    }
}

/// Baut auf dem Standardgerät, während das gewählte `fehlt`: Der Wunsch bleibt gemeldet, und der Wächter holt ihn zurück.
pub(super) async fn auf_ersatz(
    state: &Arc<AppState>,
    fehlt: String,
) -> Result<GeraetewechselErgebnis, String> {
    let geraet = wechsle_mit_id(state, None, None).await?;
    super::neuaufbau::melde_ersatz(state, &geraet.name, Some(fehlt));
    Ok(geraet)
}

pub async fn wechsle_mit_id(
    state: &Arc<AppState>,
    wunsch: Option<String>,
    endpunkt: Option<String>,
) -> Result<GeraetewechselErgebnis, String> {
    // Eine laufende Aufnahme hängt am Ringbuffer des alten Streams. Sie mitten
    // im Wechsel zu zerreissen hiesse, eine halbe Datei zu hinterlassen —
    // ein Set lässt sich nicht wiederholen.
    if state.aufnahme_am_ausgang() {
        return Err("Während einer laufenden Aufnahme lässt sich das Gerät nicht wechseln. Erst die Aufnahme beenden.".to_string());
    }

    let geraet = baue_neu(state, wunsch.clone(), endpunkt).await?;
    // Auch die Wahl von Hand beendet einen Ausfall und nennt ihr Gerät.
    let fehlt = wunsch.filter(|_| !geraet.wunsch_erfuellt);
    state.neuaufbau_steht_auf(&geraet.name, fehlt);
    info!(geraet = %geraet.name, "Ausgabegerät gewechselt");
    Ok(geraet)
}

/// Baut den Stream nach einem Ausfall neu auf.
///
/// Derselbe Weg wie [`wechsle`], mit genau einem Unterschied: Hier hat
/// niemand um etwas gebeten, sondern ein Gerät ist verschwunden. Deshalb
/// keine Absage wegen laufender Aufnahme — stattdessen wird sie
/// sauber geschlossen, bevor gebaut wird.
pub(crate) async fn nach_ausfall(
    state: &Arc<AppState>,
    grund: &str,
    wunsch: Option<String>,
) -> Result<String, String> {
    // Vor dem Bauen, nicht danach: `beende_aufnahmen` braucht den alten Griff — es
    // schaltet dessen Abgriff ab und wartet auf dessen Schreib-Thread.
    //
    // Beide Aufnahmen: Master und Mikrofon können getrennte Dateien sein, hängen
    // aber am selben `AudioHandle` — der Eingangsstrom stirbt mit demselben Tausch wie
    // die Ausgabe.
    if state.aufnahme_am_ausgang() {
        match state.beende_aufnahmen() {
            Ok(dateien) => warn!(
                dateien = dateien.join(", "),
                grund,
                "Aufnahme wegen Geräteausfall geschlossen. Die Datei ist bis hierhin \
                 vollständig; nach dem Neuaufbau eine neue starten."
            ),
            Err(e) => {
                if state.aufnahme_am_ausgang() {
                    // Eine noch aktive Producergrenze darf ihren Recorder/
                    // Audiogriff nicht durch Neuaufbau verlieren.
                    return Err(format!("Neuaufbau wartet auf Aufnahmeabschluss: {e}"));
                }
                warn!(grund, fehler = %e, "Aufnahme liess sich vor dem Neuaufbau nicht schliessen");
            }
        }
    }
    // Auch Ausfall-Neuaufbau darf keine unvorbereitete Quelle an einen neuen Stream geben.
    // Passende Sources bleiben sofort geteilt; bei niedrigerem Ersatz-Fs wird vor dem
    // Swap derselbe zeitlich begrenzte Producer benutzt, mit klarer Fehlerantwort.
    let gespeichert = crate::einstellungen::lade();
    let endpunkt = if wunsch.is_some() && wunsch == gespeichert.ausgabegeraet {
        gespeichert.ausgabegeraet_id
    } else {
        None
    };
    baue_neu(state, wunsch, endpunkt).await.map(|g| g.name)
}

/// Der gemeinsame Kern von [`wechsle`] und [`nach_ausfall`].
///
/// Eine Reihenfolge, nicht zwei. Erst den neuen Stream bauen, dann den Zustand
/// vollständig einreihen, dann den alten ablösen und echte Anwendung bestätigen — wer
/// das ein zweites Mal aufschreibt, hat ein zweites Mal die Gelegenheit, eine Zeile zu
/// vergessen.
async fn baue_neu(
    state: &Arc<AppState>,
    wunsch: Option<String>,
    endpunkt: Option<String>,
) -> Result<GeraetewechselErgebnis, String> {
    let name = wunsch.clone();
    // Der Stummschalter überlebt den Wechsel: Der neue Stream bekommt denselben Wert,
    // den die Engine beim Start gelesen hat.
    let stumm = state.stumm;
    // Cue- und Booth-Gerät werden beim Wechsel mitgebaut. Sie stehen in denselben
    // Einstellungen; damit gibt es genau einen Weg, auf dem Streams entstehen und
    // vergehen — auch wenn nur der Kopfhörer oder nur der Monitor wechselt.
    let gespeichert = crate::einstellungen::lade();
    let (cue, booth) = (gespeichert.cue_geraet, gespeichert.booth_geraet);
    let (cue_id, booth_id) = (gespeichert.cue_geraet_id, gespeichert.booth_geraet_id);
    let mikro = gespeichert.mic_geraet;
    let mikro_id = gespeichert.mic_geraet_id;
    // Ein frischer Thread je Versuch, nicht der `spawn_blocking`-Pool. Ein
    // Pool-Thread wird wiederverwendet und trägt deshalb das COM-Apartment, das
    // irgendein früherer Auftrag auf ihm hinterlassen hat; WASAPI hängt genau daran.
    let (fertig_tx, fertig_rx) = tokio::sync::oneshot::channel();
    let bauthread = std::thread::Builder::new()
        .name("hades-geraeteaufbau".into())
        .spawn(move || {
            let ergebnis = crate::audio::starte_mit_endpunkten(
                name.as_deref(),
                cue.as_deref(),
                booth.as_deref(),
                mikro.as_deref(),
                crate::audio::EndpunktWuensche {
                    ausgabe: endpunkt.as_deref(),
                    cue: cue_id.as_deref(),
                    booth: booth_id.as_deref(),
                    mikro: mikro_id.as_deref(),
                },
                stumm,
            );
            // Bei jedem gescheiterten Versuch Thread und Apartment. Der Fehlertext allein sagt
            // nicht, wer ihn ausgelöst hat.
            if let Err(fehler) = &ergebnis {
                warn!(
                    thread = %super::neuaufbau::threadname(),
                    apartment = super::neuaufbau::com_apartment(),
                    fehler = %fehler,
                    "Geräteaufbau gescheitert"
                );
            }
            let _ = fertig_tx.send(ergebnis);
        })
        .map_err(|e| format!("Aufbau-Thread liess sich nicht starten: {e}"))?;
    // Der Griff wird fallen gelassen, nicht gejoint: `audio::starte` hat eine
    // eigene Zehn-Sekunden-Frist, der Thread endet also in jedem Fall — und
    // ein `join` hier wäre genau das Warten, das der Steuer-Pfad nicht darf.
    drop(bauthread);
    let neu = fertig_rx
        .await
        .map_err(|_| "Aufbau abgebrochen: der Bauthread ist gefallen".to_string())?
        .map_err(|e| e.to_string())?;

    let geraet = neu.geraet().to_string();
    let ergebnis = GeraetewechselErgebnis {
        name: geraet.clone(),
        endpunkt_id: neu.geraet_id().map(str::to_string),
        wunsch_erfuellt: neu.wunsch_erfuellt(),
        cue: BuswahlErgebnis::aus(neu.cue()),
        booth: BuswahlErgebnis::aus(neu.booth()),
    };

    // Die Sequenzer-Clips auf die Rate des neuen Geräts wandeln — als Aufträge des
    // Haushalts und vor der Folge: Die Wandlung braucht Zeit und allokiert, unter dem
    // Schloss der Folge hätte sie jeden Befehl der Oberfläche aufgehalten. Der alte Stream
    // spielt währenddessen weiter; die Folge sucht danach nur noch nach.
    let wandlungen = clips_fuer_rate(state, neu.abtastrate).await?;

    // Snapshot, vollständige Einreihung und Handle-Tausch liegen in derselben Folge wie
    // Sync-Berechnung und -Sendung. Dadurch kann alte Telemetrie niemals als
    // Sync-Befehl im neuen Ring landen.
    let mut neuer_handle = Some(neu);
    let vorherige_frist = Instant::now() + WIEDERAUFBAU_FRIST;
    let WiederaufbauUebernahme {
        alt,
        schnitt_alt,
        hatte_vorher,
        anzahl,
        bestaetigung,
    } = loop {
        // Erneut unter demselben Schloss prüfen: Ein anderer Geräteauftrag
        // könnte während unseres Aufbaus seinen neuen Handle publiziert haben.
        let schritt = state.in_audio_spiegel_folge(|| {
            uebernehme_wiederaufbau(state, &mut neuer_handle, &wandlungen)
        })?;
        if let Some(uebernommen) = schritt {
            break uebernommen;
        }
        if let Some((anforderung, telemetrie)) = offener_wiederaufbau(state) {
            // Weder RwLock noch Spiegelschloss liegen über await. Der aktuelle
            // Handle bleibt veröffentlicht und kann seine Folge abarbeiten.
            warte_wiederaufbau(anforderung, telemetrie, vorherige_frist).await?;
        }
        // Auch die Wiederholung selbst ist begrenzt: Bestätigung oder ein
        // zwischenzeitlicher weiterer Tausch können den offenen Beleg genau
        // zwischen der gesperrten Prüfung und dem Lesen verschwinden lassen.
        if Instant::now() >= vorherige_frist {
            return Err("Gerätewechsel nicht übernommen: Fortsetzungsfrist nach vorherigem Wiederaufbau abgelaufen; kein neuer Snapshot übernommen".into());
        }
        tokio::task::yield_now().await;
    };

    // Renderer und Quellen gehören zum alten Gerät. Ihr vollständiger Zustand
    // fällt außerhalb von Audio-, Schnitt- und Spiegelschloss auf dem Blockingpool.
    drop(tokio::task::spawn_blocking(move || drop(schnitt_alt)));
    // Der alte Griff fällt ausserhalb beider Schlösser. Sein Drop stoppt
    // den alten Audio-Thread und darf die Steuerfolge nicht blockieren.
    drop(alt);
    // Der Aufnahme-Rückkanal gehörte dem alten Ring. Was noch darin liegt, ist ein
    // Lese-Griff auf einen Ring, den niemand mehr füllt; `starte_aufnahme` hätte ihn
    // beim übernächsten Mal in der Hand und schriebe eine WAV mit null Frames.
    let weggeworfen = state.leere_aufnahme_rueckkanal();
    if weggeworfen > 0 {
        info!(
            griffe = weggeworfen,
            "Aufnahme-Rückkanal geleert — die Griffe gehörten zum alten Ring"
        );
    }
    if !hatte_vorher {
        info!(geraet = %geraet, "Stream gebaut — es lief vorher keine Ausgabe");
        return Ok(ergebnis);
    }

    if let Some((anforderung, telemetrie)) = bestaetigung {
        warte_wiederaufbau(anforderung, telemetrie, Instant::now() + WIEDERAUFBAU_FRIST).await?;
    }
    info!(geraet = %geraet, befehle = anzahl, "Zustand im neuen Stream vom Callback angewendet");
    Ok(ergebnis)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine Momentaufnahme mit erkennbaren Werten, ohne Soundkarte.
    /// Ein winziger Clip-Puffer für die Proben — kein Dateisystem nötig.
    ///
    /// Die Wiederherstellung reicht `Arc`s weiter und dekodiert nicht; ein
    /// Test dafür braucht darum keine Datei, nur einen geteilten Puffer.
    fn probe_clip() -> GeteilterTrack {
        Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![0.25f32; 64].into_boxed_slice(),
            2,
            48_000,
            32,
        ))
    }

    fn probe() -> Momentaufnahme {
        let mut mischung = Mischung::default();
        mischung.deck_gain_db[0] = -6.0;
        // Ein anderes Deck und ein anderer Wert als der Kanalfader, damit
        // `trim_wird_uebernommen` nicht aus Versehen dessen Befehl trifft.
        mischung.deck_trim_db[1] = 6.0;
        // Deck B faehrt eine andere Kennlinie und hat sein Mittenband am oberen Anschlag.
        // Beides zusammen erst macht den Unterschied messbar.
        mischung.boost_db[1] = 10.0;
        mischung.eq[1][dsp::Band::Mitte.index()] = 1.0;
        mischung.crossfader = -1.0;
        mischung.filter[1] = 0.5;
        // Vier verschiedene Werte, und keiner die Vorgabe.
        //
        // Der Test vergleicht die ganze Reihe auf einmal.
        mischung.seq_stimme_gain_db = std::array::from_fn(|i| -60.0 + i as f32 * 2.0);
        // Ein Kanalzug, der nicht auf der Vorgabe steht: Sonst bestuende ein Test, der
        // seine Uebernahme prueft, auch dann, wenn `sequenzerbefehle` ihn gar nicht
        // mitschickte.
        mischung.seq_stimme_eq[Stimme::Kick.index()] = [0.0, 0.5, 0.5];
        mischung.seq_stimme_filter[Stimme::Snare.index()] = -0.6;
        mischung.seq_stimme_filter_typ[Stimme::HiHat.index()] =
            super::super::protocol::Filterwahl::Hp;
        // Ein gedrückter PFL-Knopf auf Deck B und Cue-Werte, die keine
        // Vorgabe sind — sonst prüfte der Test zweimal dieselbe Konstante.
        mischung.pfl[1] = true;
        mischung.cue_mix = 0.75;
        mischung.cue_pegel_db = -12.0;
        // Eine Crossfader-Seite, die nicht die Vorgabe ist: Kanal 2 steht per Vorgabe auf
        // „durch". Ohne diese Zeile bestünde ein Test, der die Übernahme prüft, auch dann,
        // wenn `mischungsbefehle` die Seite gar nicht mitschickte.
        mischung.xfade_seite[2] = super::super::protocol::XfadeSeite::A;
        // Die Crossfader-FORM steht bewusst nicht hier, sondern in
        // `crossfader_form_ueberlebt_den_neuaufbau`: Der Hamster vertauscht die Seiten,
        // und `crossfader_wird_als_gains_uebernommen` oben prüft genau diese Zuordnung.
        // Eine Probe, die beides zugleich will, hätte einen der beiden Tests zu einer
        // Aussage über den anderen gemacht.
        let mut muster = [[false; SCHRITTE]; MAX_STIMMEN];
        muster[Stimme::Kick.index()][0] = true;
        muster[Stimme::Snare.index()][4] = true;
        Momentaufnahme {
            effektfolgen: Vec::new(),
            deck_inhalt: [crate::server::protocol::Deckinhalt::Track; MAX_KANAELE],
            mischung,
            // Ein Slot, der nicht auf der Vorgabe steht: Sonst bestuende ein Test, der seine
            // Uebernahme prueft, auch ohne sie.
            kanal_effekte: {
                let mut k = [super::super::protocol::KanalEffektBericht::default(); MAX_KANAELE];
                k[1].umgangen = false;
                k[1].anteil = 0.4;
                k[1].typ = super::super::protocol::EffektWahl::Hall;
                k
            },
            // Ein Mithören, das nicht auf der Vorgabe steht: Anlage an, Kopfhörer aus, −12 statt −6 dB. Mit der
            // Vorgabe bestünde der Test unten auch dann, wenn nichts mitgeschickt würde.
            mithoeren: super::super::state::Mithoerwunsch {
                anlage: true,
                kopfhoerer: false,
                db: -12.0,
                ring_uebergeben: true,
            },
            seq: SeqInhalt {
                spielweisen: [super::super::state::SeqSpielstand::default(); MAX_STIMMEN],
                laeuft: true,
                bpm: 145.0,
                // Sechs Stimmen, nicht vier: Der Test soll merken, wenn die Zahl beim
                // Geraetewechsel verlorengeht.
                stimmen: 6,
                groove: crate::server::Groove::default(),
                // Eine Ratsche und eine Gruppe, beide nicht auf der Vorgabe: Sonst bestünde ein
                // Test, der ihre Übernahme prüft, auch dann, wenn `sequenzerbefehle` sie gar nicht
                // mitschickte. Ein Klang, der nicht die Vorgabe ist - sonst merkte der Test nicht,
                // wenn die Wahl beim Wechsel verlorengeht, genau wie bei den sechs Stimmen unten.
                klang_param: {
                    let mut w = [crate::audio::KlangParam::vorgaben(); MAX_STIMMEN];
                    w[5][crate::audio::KlangParam::Guete.index()] = 7.5;
                    w
                },
                klang: {
                    let mut k = std::array::from_fn(crate::audio::Klangart::vorgabe);
                    k[5] = crate::audio::Klangart::Kick;
                    k
                },
                choke: {
                    let mut c = [0; MAX_STIMMEN];
                    c[Stimme::HiHat.index()] = 1;
                    c[Stimme::Snare.index()] = 1;
                    c
                },
                note: 40,
                // Ein bearbeiteter Platz, der nicht der erste ist: Sonst bestünde jeder Test unten
                // auch dann, wenn der Platz verlorenginge — auf Platz 0 landet der Inhalt ohnehin.
                platz: 5,
                // Zwei Plaetze mit Inhalt: Platz 5 ist der bearbeitete, Platz 2 traegt ein
                // eigenes Muster. Ohne den zweiten merkte kein Test, dass die sieben anderen
                // Plaetze beim Neuaufbau verlorengingen.
                muster_alle: {
                    let mut m = [[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
                    m[5] = muster;
                    m[2][Stimme::HiHat.index()][3] = true;
                    m
                },
                // Schrittnoten, Notenlaengen und Anschlagstaerken abseits der
                // Vorgaben des frischen Sequenzers (36 / 1 / 100) - und je
                // Stimme verschieden, damit ein Test, der alles auf dieselbe
                // Stimme schriebe, auffliegt. Auf dem bearbeiteten Platz;
                // Platz 2 traegt seine eigene Note.
                noten_alle: {
                    let mut n = [[[36u8; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
                    n[5] = std::array::from_fn(|s| {
                        std::array::from_fn(|schritt| 48 + (s as u8) + (schritt as u8 % 3))
                    });
                    n[2][Stimme::Bass.index()][0] = 48;
                    n
                },
                gates_alle: {
                    let mut g = [[1u8; SCHRITTE]; crate::audio::SLOTS];
                    g[5] = std::array::from_fn(|schritt| 1 + (schritt as u8 % 4));
                    g
                },
                velocity_alle: {
                    let mut v = [[[crate::audio::VELOCITY_VORGABE; SCHRITTE]; MAX_STIMMEN];
                        crate::audio::SLOTS];
                    v[5] = std::array::from_fn(|s| {
                        std::array::from_fn(|schritt| 20 + (s as u8) * 3 + (schritt as u8 % 5))
                    });
                    v
                },
                // Eine Ratsche nicht auf der Vorgabe: Sonst bestuende ein
                // Test, der ihre Uebernahme prueft, auch dann, wenn
                // `platzbefehle` sie gar nicht mitschickte.
                ratchet_alle: {
                    let mut r = [[[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN];
                        crate::audio::SLOTS];
                    r[5][Stimme::HiHat.index()][3] = 3;
                    r
                },
                // Eine Kette mit zwei Gliedern, beide abseits der Vorgabe.
                ketten_laenge: 2,
                kette: vec![[5, 3], [2, 1]],
                // Schrittnoten, Notenlängen und Anschlagstärken abseits der
                // Vorgaben des frischen Sequenzers (36 / 1 / 100) — und je
                // Stimme verschieden, damit ein Test, der alles auf dieselbe
                // Stimme schriebe, auffliegt.
                // Eine eingeschaltete Rampe auf dem bearbeiteten Platz: Die
                // Vorgabe ist „aus", und ein Test gegen die Vorgabe bestuende
                // auch ohne Wiederherstellung.
                automation_alle: {
                    let mut a = [crate::audio::Automation::default(); crate::audio::SLOTS];
                    a[5] = crate::audio::Automation {
                        an: true,
                        ziel: crate::audio::AutoZiel::BassFilter,
                        von: 0.2,
                        bis: 0.8,
                        start: 2,
                        laenge: 8,
                    };
                    a
                },
                // Ein Clip auf einer Stimme, die nicht die erste ist.
                clips: {
                    let mut c: [Option<GeteilterTrack>; MAX_STIMMEN] =
                        [const { None }; MAX_STIMMEN];
                    c[Stimme::Snare.index()] = Some(probe_clip());
                    c
                },
                geraete: Vec::new(),
                busse: None,
                kanalzug: Default::default(),
            },
            // Kein Deck steht auf Sequenzer - die Tests, die das
            // brauchen, setzen es selbst.
            seq_decks: Vec::new(),
            ton_an: false,
            mono_vorschau: false,
            // Ein Effekt-Slot, der nicht auf der Vorgabe steht: anderer Typ, aufgezogener
            // Send, andere Zahlen. Mit der Vorgabe (Echo, Send 0) bestünde der Test unten auch
            // dann, wenn der Slot beim Neuaufbau verlorenginge.
            effekt: super::super::protocol::EffektBericht {
                typ: super::super::protocol::EffektWahl::Hall,
                send: 0.4,
                beats: 1.0,
                bpm: 140.0,
                laenge: 3.5,
                daempfung: 0.25,
            },
            // `from_fn` statt einzeln hingeschriebener Decks: Es sind MAX_KANAELE.
            decks: std::array::from_fn(|_| DeckStand {
                track: None,
                position: 0,
                laeuft: false,
                pitch: 1.0,
                loop_an: false,
                loop_naht_sanft: false,
                loop_von: 0,
                loop_bis: 0,
                keylock: false,
                slip: None,
                transport_nummer: 0,
            }),
        }
    }

    #[tokio::test]
    async fn zweiter_umbau_wartet_und_timeout_bewahrt_die_ganze_anforderung() {
        let mut auf = probe();
        let quelle = Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![0.125; 192_000 * 2].into_boxed_slice(),
            2,
            48_000,
            192_000,
        ));
        auf.decks[0].track = Some(DeckWiederaufbauQuelle::Resident(Arc::clone(&quelle)));
        auf.decks[0].position = 45_123;
        auf.decks[0].laeuft = true;
        auf.decks[0].loop_an = true;
        auf.decks[0].loop_naht_sanft = true;
        auf.decks[0].loop_von = 24_000;
        auf.decks[0].loop_bis = 168_000;
        auf.decks[0].slip = Some(200_123.5);
        let wunsch = wiederaufbau_wuensche(&auf);
        let (mut alt, _alt_rx) = crate::audio::AudioHandle::fuer_reglermessung_test(4_096, 100);
        alt.sende_wiederaufbau(wunsch, Vec::new()).unwrap();
        let tele = Arc::clone(alt.telemetrie());
        let state = AppState::mit_audio("127.0.0.1:1", Some(alt), None, true).unwrap();
        state.setze_deck_track(DeckId::A, Some(quelle));
        let (neu, mut neu_rx) = crate::audio::AudioHandle::fuer_reglermessung_test(4_096, 101);
        let mut neu = Some(neu);
        let mut versuch = || {
            state.in_audio_spiegel_folge(|| {
                uebernehme_wiederaufbau(&state, &mut neu, &ClipWandlungen::leer())
            })
        };
        assert!(versuch().unwrap().is_none());
        assert_eq!(state.audio().as_ref().unwrap().stream_generation(), 100);
        assert!(
            neu_rx.pop().is_err(),
            "zweiter Wunsch hat nichts auf seinem Ring verändert"
        );
        assert!(
            momentaufnahme(&state).is_none(),
            "kein neuer Nullstand als Gesamtzustand"
        );
        let (anforderung, kanal) = offener_wiederaufbau(&state).unwrap();
        let fehler = warte_wiederaufbau(anforderung, kanal, Instant::now())
            .await
            .unwrap_err();
        assert!(
            fehler.contains("45123") && fehler.contains("168000") && fehler.contains("200123.5")
        );
        assert_eq!(offener_wiederaufbau(&state).unwrap().0.decks, wunsch);
        tele.wiederaufbau_angewendet.store(99, Ordering::Release);
        assert!(
            versuch().unwrap().is_none(),
            "alte Bestätigung entsperrt keinen neuen Stream"
        );

        // Diese steuerseitige Fixture setzt tatsächliche Werte ausdrücklich;
        // die getrennten Callbacktests prüfen ihren echten Schreiber.
        let deck = &tele.decks[0];
        deck.position.store(45_123, Ordering::Relaxed);
        deck.laeuft.store(true, Ordering::Relaxed);
        deck.loop_an.store(true, Ordering::Relaxed);
        deck.loop_naht_sanft.store(true, Ordering::Relaxed);
        deck.loop_von.store(24_000, Ordering::Relaxed);
        deck.loop_bis.store(168_000, Ordering::Relaxed);
        deck.setze_slip_position_fuer_test(Some(200_123.5));
        tele.wiederaufbau_angewendet.store(100, Ordering::Release);
        let uebernommen = versuch().unwrap().unwrap();
        assert!(neu.is_none());
        assert_eq!(state.audio().as_ref().unwrap().stream_generation(), 101);
        let alle: Vec<_> = std::iter::from_fn(|| neu_rx.pop().ok()).collect();
        assert!(
            alle.iter()
                .any(|b| matches!(b, AudioBefehl::DeckSuche(DeckId::A, 45_123)))
        );
        assert!(
            alle.iter()
                .any(|b| matches!(b, AudioBefehl::DeckLoop(DeckId::A, 24_000, 168_000)))
        );
        assert!(
            alle.iter()
                .any(|b| matches!(b, AudioBefehl::DeckLoopNaht(DeckId::A, true)))
        );
        assert!(
            alle.iter()
                .any(|b| matches!(b, AudioBefehl::DeckPlay(DeckId::A)))
        );
        assert!(matches!(
            alle.last(),
            Some(AudioBefehl::WiederaufbauMarke(101))
        ));
        drop(uebernommen);

        // Nach Bestätigung gelten spätere wirkliche Loop-/Seek-/Play-Werte.
        let tele = Arc::clone(state.audio().as_ref().unwrap().telemetrie());
        tele.wiederaufbau_angewendet.store(101, Ordering::Release);
        tele.decks[0].loop_an.store(false, Ordering::Relaxed);
        tele.decks[0].position.store(72_123, Ordering::Relaxed);
        tele.decks[0].laeuft.store(false, Ordering::Relaxed);
        let aktuell = momentaufnahme(&state).unwrap();
        assert!(!aktuell.decks[0].loop_an);
        assert!(!aktuell.decks[0].laeuft);
        assert_eq!(aktuell.decks[0].position, 72_123);
    }

    #[test]
    fn ringablehnung_veroeffentlicht_keinen_halben_geraeteumbau() {
        let (alt, _alt_rx) = crate::audio::AudioHandle::fuer_reglermessung_test(4_096, 100);
        let state = AppState::mit_audio("127.0.0.1:1", Some(alt), None, true).unwrap();
        let (neu, mut neu_rx) = crate::audio::AudioHandle::fuer_reglermessung_test(4, 101);
        let mut neu = Some(neu);
        assert!(
            state
                .in_audio_spiegel_folge(|| {
                    uebernehme_wiederaufbau(&state, &mut neu, &ClipWandlungen::leer())
                })
                .is_err()
        );
        assert!(neu.is_some());
        assert_eq!(state.audio().as_ref().unwrap().stream_generation(), 100);
        assert!(neu_rx.pop().is_err());
        assert!(momentaufnahme(&state).is_some());
    }

    #[test]
    fn dateiframes_und_paused_transport_bleiben_bei_anderer_ausgaberate_erhalten() {
        for ausgaberate in [44_100.0, 48_000.0] {
            for laeuft in [false, true] {
                let mut auf = probe();
                auf.decks[0] = DeckStand {
                    track: Some(DeckWiederaufbauQuelle::Resident(Arc::new(
                        crate::decode::TrackPuffer::fuer_test(
                            vec![0.125; 192_000 * 2].into_boxed_slice(),
                            2,
                            48_000,
                            192_000,
                        ),
                    ))),
                    position: 45_123,
                    laeuft,
                    transport_nummer: 8,
                    pitch: 1.0,
                    loop_an: true,
                    loop_naht_sanft: false,
                    loop_von: 24_000,
                    loop_bis: 168_000,
                    keylock: false,
                    slip: Some(180_123.5),
                };
                let mut liste = Vec::new();
                deckbefehle(DeckId::A, &auf.decks[0], &mut liste);
                let mut mixer = crate::audio::Mixer::neu(ausgaberate);
                for b in liste {
                    drop(mixer.befehl(b));
                }
                let d = mixer.deck(DeckId::A);
                assert_eq!(d.position(), 45_123);
                assert_eq!(d.loop_grenzen(), Some((24_000, 168_000)));
                assert_eq!(d.laeuft(), laeuft);
                assert_eq!(d.slip_position(), Some(180_123.5));
            }
        }
    }

    /// Ein Deck-Sequenzer ueberlebt den Geraetewechsel.
    #[test]
    fn ein_deck_sequenzer_ueberlebt_den_geraetewechsel() {
        use crate::server::protocol::Deckinhalt;

        // Kontrolle zuerst: Ohne Umschalten steht der Befehl nicht drin.
        let ohne = befehle(&probe(), 48_000.0);
        assert!(
            !ohne
                .iter()
                .any(|x| matches!(x, AudioBefehl::SeqDeckSetzen(..))),
            "ein Deck auf Tonspur baut trotzdem einen Sequenzer auf"
        );

        let mut auf = probe();
        auf.deck_inhalt[DeckId::B.index()] = Deckinhalt::Sequenzer;
        let mit = befehle(&auf, 96_000.0);

        let gesetzt: Vec<DeckId> = mit
            .iter()
            .filter_map(|x| match x {
                AudioBefehl::SeqDeckSetzen(d, Some(_)) => Some(*d),
                _ => None,
            })
            .collect();
        assert_eq!(
            gesetzt,
            vec![DeckId::B],
            "genau Deck B bekommt seinen Sequenzer zurueck"
        );

        // Und die Rate: Der Kasten muss mit 96 kH gebaut sein, nicht mit der
        // alten. Sichtbar am eigenen Tempo, das der Sequenzer aus der Rate
        // rechnet — hier genuegt, dass er ueberhaupt einer ist und dass die
        // Liste ihn einmal enthaelt.
        assert_eq!(
            mit.iter()
                .filter(|x| matches!(x, AudioBefehl::SeqDeckSetzen(..)))
                .count(),
            1,
            "der Sequenzer kommt doppelt in die Liste"
        );
    }

    /// Ein Deck-Sequenzer kommt mit seinem Muster zurueck.
    ///
    /// Es unterscheidet sich vom Muster des globalen: Sonst bestuende der Test auch
    /// dann, wenn die Liste zweimal den globalen aufbaute.
    #[test]
    fn ein_deck_sequenzer_kommt_mit_seinem_muster_zurueck() {
        use crate::server::protocol::Deckinhalt;

        let mut auf = probe();
        auf.deck_inhalt[DeckId::B.index()] = Deckinhalt::Sequenzer;
        let mut eigen = probe().seq;
        eigen.bpm = 90.0;
        eigen.stimmen = 11;
        eigen.muster_alle = [[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        eigen.muster_alle[0][Stimme::HiHat.index()][7] = true;
        eigen.klang = std::array::from_fn(crate::audio::Klangart::vorgabe);
        eigen.klang[2] = crate::audio::Klangart::Snare;
        eigen.platz = 0;
        eigen.laeuft = false;
        auf.seq_decks = vec![(DeckId::B, eigen)];

        let liste = befehle(&auf, 48_000.0);
        let an_b: Vec<&SeqBefehl> = liste
            .iter()
            .filter_map(|x| match x {
                AudioBefehl::Seq(Seqadresse::Deck(d), b) if *d == DeckId::B => Some(b),
                _ => None,
            })
            .collect();
        assert!(!an_b.is_empty(), "Deck B bekommt gar keinen Befehl");

        assert!(
            an_b.iter()
                .any(|b| matches!(b, SeqBefehl::Bpm(x) if (*x - 90.0).abs() < 1e-9)),
            "das Tempo von Deck B fehlt"
        );
        assert!(
            an_b.iter().any(|b| matches!(
                b,
                SeqBefehl::StimmenZahl(11) | SeqBefehl::Spurspeicher(_, 11)
            )),
            "die Stimmenzahl von Deck B fehlt"
        );
        assert!(
            an_b.iter().any(|b| matches!(
                b,
                SeqBefehl::Schritt(st, 7, true) if st.index() == Stimme::HiHat.index()
            )),
            "der gesetzte Schritt von Deck B fehlt"
        );
        assert!(
            an_b.iter().any(|b| matches!(
                b,
                SeqBefehl::Klang(st, a) if st.index() == 2 && *a == crate::audio::Klangart::Snare
            )),
            "der Klang von Deck B fehlt"
        );

        // Der Kasten zuerst. Sein Inhalt darf erst danach in den Ring,
        // sonst traefe er einen Sequenzer, den es noch nicht gibt — und der
        // Callback verwuerfe ihn.
        let kasten = liste
            .iter()
            .position(|x| matches!(x, AudioBefehl::SeqDeckSetzen(d, Some(_)) if *d == DeckId::B))
            .expect("der Kasten fehlt");
        let erster_inhalt = liste
            .iter()
            .position(|x| matches!(x, AudioBefehl::Seq(Seqadresse::Deck(d), _) if *d == DeckId::B))
            .expect("der Inhalt fehlt");
        assert!(
            kasten < erster_inhalt,
            "der Inhalt kommt VOR dem Kasten: {kasten} vs {erster_inhalt}"
        );

        // Und der globale behaelt seins. Ohne diese Zusicherung bestuende
        // der Test auch dann, wenn die Deck-Werte den globalen mit
        // ueberschrieben.
        let an_global: Vec<&SeqBefehl> = liste
            .iter()
            .filter_map(|x| match x {
                AudioBefehl::Seq(Seqadresse::Global, b) => Some(b),
                _ => None,
            })
            .collect();
        assert!(
            an_global
                .iter()
                .any(|b| matches!(b, SeqBefehl::Bpm(x) if (*x - 145.0).abs() < 1e-9)),
            "der globale hat sein Tempo verloren"
        );
        assert!(
            !an_global
                .iter()
                .any(|b| matches!(b, SeqBefehl::Bpm(x) if (*x - 90.0).abs() < 1e-9)),
            "das Tempo von Deck B ist beim globalen gelandet"
        );
    }

    /// Eigene Deckstimmen bekommen ihren vollständigen angenommenen Kanalzug, niemals
    /// den Stimmenblock der globalen Mischung.
    #[test]
    fn ein_deck_sequenzer_bekommt_die_mischung_des_globalen_nicht() {
        use crate::server::protocol::Deckinhalt;
        let mut auf = probe();
        auf.deck_inhalt[DeckId::B.index()] = Deckinhalt::Sequenzer;
        let mut deck = probe().seq;
        let mut deck_mischung = Mischung::default();
        deck_mischung.seq_stimme_gain_db[Stimme::Kick.index()] = -12.0;
        deck_mischung.seq_stimme_eq[Stimme::Kick.index()][dsp::Band::Tief.index()] = 1.0;
        deck_mischung.seq_stimme_filter[Stimme::Snare.index()] = 0.35;
        deck.kanalzug = super::super::state::SeqKanalzug::aus_mischung(&deck_mischung);
        auf.seq_decks = vec![(DeckId::B, deck)];
        let liste = befehle(&auf, 48_000.0);
        let werte = |adresse: Seqadresse| {
            let mut pegel = None;
            let mut tief = None;
            let mut filter = None;
            for b in &liste {
                let AudioBefehl::Seq(a, b) = b else { continue };
                if *a != adresse {
                    continue;
                }
                match b {
                    SeqBefehl::StimmeGain(s, v) if *s == Stimme::Kick => pegel = Some(*v),
                    SeqBefehl::StimmeEq(s, dsp::Band::Tief, v) if *s == Stimme::Kick => {
                        tief = Some(*v)
                    }
                    SeqBefehl::StimmeFilter(s, v, _) if *s == Stimme::Snare => filter = Some(*v),
                    _ => {}
                }
            }
            (pegel, tief, filter)
        };
        let global = werte(Seqadresse::Global);
        let deck = werte(Seqadresse::Deck(DeckId::B));
        assert_eq!(
            global,
            (
                Some(crate::audio::stimme_faktor(
                    auf.mischung.seq_stimme_gain_db[0]
                )),
                Some(0.0),
                Some(-0.6),
            )
        );
        assert_eq!(
            deck,
            (
                Some(crate::audio::stimme_faktor(-12.0)),
                Some(dsp::knopf_zu_gain(
                    1.0,
                    true,
                    dsp::MAX_BOOST_DB,
                    dsp::MIN_EQ_DB
                )),
                Some(0.35),
            )
        );
        assert_ne!(
            global, deck,
            "Die Quelle der Klangwerte ist tatsächlich unterscheidbar"
        );
        assert!(liste.iter().any(|b| matches!(
            b,
            AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::GainDb(_))
        )));
        assert!(
            !liste.iter().any(|b| matches!(
                b,
                AudioBefehl::Seq(Seqadresse::Deck(DeckId::B), SeqBefehl::GainDb(_))
            )),
            "Gesamtpegel bleibt am Kanalzug des Decks"
        );
    }

    #[test]
    fn die_klangwahl_wird_uebernommen() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            b.iter().any(|x| matches!(
                x,
                AudioBefehl::Seq(_, SeqBefehl::Klang(s, a))
                    if s.index() == 5 && *a == crate::audio::Klangart::Kick
            )),
            "der gewaehlte Klang von Spur 6 fehlt in der Befehlsfolge"
        );
        // Und die Kontrolle: Was auf der Vorgabe steht, wird nicht
        // geschickt — sonst waere der Ring nach jedem Wechsel voll mit
        // Befehlen, die nichts aendern.
        assert!(
            !b.iter().any(
                |x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Klang(s, _)) if s.index() == 0)
            ),
            "die Vorgabe wird unnoetig mitgeschickt"
        );
    }

    /// Die Regler des Klangs überstehen einen Gerätewechsel.
    ///
    /// Die Vorlage stellt auf Spur 6 eine Güte von 7,5 — ein Wert, der nicht die
    /// Vorgabe ist.
    #[test]
    fn die_regler_des_klangs_werden_uebernommen() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            b.iter().any(|x| matches!(
                x,
                AudioBefehl::Seq(_, SeqBefehl::KlangParam(s, p, w))
                    if s.index() == 5
                        && *p == crate::audio::KlangParam::Guete
                        && (*w - 7.5).abs() < 1e-6
            )),
            "die Guete von Spur 6 fehlt in der Befehlsfolge"
        );
        // Und die Kontrolle: Was auf der Vorgabe steht, wird nicht geschickt.
        assert!(
            !b.iter().any(|x| matches!(
                x,
                AudioBefehl::Seq(_, SeqBefehl::KlangParam(s, p, _))
                    if s.index() == 0 && *p == crate::audio::KlangParam::Guete
            )),
            "die Vorgabe wird unnoetig mitgeschickt"
        );
        // Und die Reihenfolge: erst der Klang, dann seine Regler.
        let klang = b.iter().position(
            |x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Klang(s, _)) if s.index() == 5),
        );
        let regler = b.iter().position(|x| {
            matches!(x, AudioBefehl::Seq(_, SeqBefehl::KlangParam(s, p, _))
                if s.index() == 5 && *p == crate::audio::KlangParam::Guete)
        });
        assert!(
            klang.is_some() && regler.is_some() && klang < regler,
            "der Regler steht vor seinem Klang: {klang:?} gegen {regler:?}"
        );
    }

    #[test]
    fn kanalfader_wird_uebernommen() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            b.iter().any(|x| matches!(
                x,
                AudioBefehl::DeckGainDb(d, g)
                    if *d == DeckId::A && (*g + 6.0).abs() < 1e-6
            )),
            "der Kanalfader von Deck A fehlt in der Befehlsfolge"
        );
    }

    /// Der Trim uebersteht einen Geraetewechsel - wie der Kanalfader, und aus demselben
    /// Grund: Der neue Stream beginnt beim Faktor 1,0, waehrend die Oberflaeche weiter
    /// +6 dB zeigt.
    #[test]
    fn trim_wird_uebernommen() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            b.iter().any(|x| matches!(
                x,
                AudioBefehl::DeckTrimDb(d, g)
                    if *d == DeckId::B && (*g - 6.0).abs() < 1e-6
            )),
            "der Trim von Deck B fehlt in der Befehlsfolge"
        );
    }

    /// Die Kennlinie uebersteht einen Geraetewechsel.
    ///
    /// Nach dem Muster von `trim_wird_uebernommen`, aber mit einem
    /// Unterschied: Die Kennlinie geht gar nicht als eigener Befehl an den
    /// Callback - sie steckt im Faktor jedes Bandes. Geprueft wird deshalb
    /// die Zahl, die wirklich geschickt wird.
    #[test]
    fn kennlinie_wird_uebernommen() {
        let b = befehle(&probe(), 48_000.0);
        let soll = 10f32.powf(10.0 / 20.0);
        assert!(
            b.iter().any(|x| matches!(
                x,
                AudioBefehl::DeckEqGain(d, band, g)
                    if *d == DeckId::B && *band == dsp::Band::Mitte && (*g - soll).abs() < 1e-4
            )),
            "das Mittenband von Deck B kam nicht mit der 10-dB-Kurve: {b:?}"
        );
        // Kontrolle: Deck A hat die Vorgabe und seine Baender in der Mitte -
        // dort muss trotz allem der neutrale Faktor 1,0 stehen.
        assert!(
            b.iter().any(|x| matches!(
                x,
                AudioBefehl::DeckEqGain(d, band, g)
                    if *d == DeckId::A && *band == dsp::Band::Mitte && (*g - 1.0).abs() < 1e-6
            )),
            "Deck A steht neutral und muesste den Faktor 1,0 bekommen"
        );
    }

    /// Der Kanalzug je Stimme ueberlebt den Geraetewechsel.
    #[test]
    fn der_kanalzug_ueberlebt_den_geraetewechsel() {
        let auf = probe();
        let liste = befehle(&auf, 48_000.0);

        // Der Kill auf dem Tiefband der Kick - und zwar als fertiger Faktor
        // null, nicht als Reglerstellung.
        let kill = liste.iter().any(|b| {
            matches!(b, AudioBefehl::Seq(_, SeqBefehl::StimmeEq(s, dsp::Band::Tief, f))
                if s.index() == Stimme::Kick.index() && *f == 0.0)
        });
        assert!(kill, "der Tiefband-Kill der Kick kommt nicht mit");

        let filter = liste.iter().any(|b| {
            matches!(b, AudioBefehl::Seq(_, SeqBefehl::StimmeFilter(s, u, _))
                if s.index() == Stimme::Snare.index() && (*u + 0.6).abs() < 1e-6)
        });
        assert!(filter, "die Filterstellung der Snare kommt nicht mit");

        let typ = liste.iter().any(|b| {
            matches!(b, AudioBefehl::Seq(_, SeqBefehl::StimmeFilterTyp(s, dsp::Filterart::Hoch))
                if s.index() == Stimme::HiHat.index())
        });
        assert!(typ, "die Filterart der HiHat kommt nicht mit");

        // Kontrolle: Was auf der Vorgabe steht, wird nicht geschickt - ein
        // neutraler Zug wird ohnehin umgangen, und vierundzwanzig Einsen
        // waeren Ballast im Ringbuffer.
        let neutral = liste.iter().any(|b| {
            matches!(b, AudioBefehl::Seq(_, SeqBefehl::StimmeEq(s, _, f))
                if s.index() == Stimme::Bass.index() && *f == 1.0)
        });
        assert!(!neutral, "ein neutrales Band wird trotzdem geschickt");
    }

    /// Die vier Stimmenpegel ueberstehen einen Geraetewechsel.
    ///
    /// Nach dem Vorbild von `kanalfader_wird_uebernommen`, und aus demselben
    /// Grund: Der neue Stream beginnt bei null. Was hier nicht in der Liste
    /// steht, steht danach wieder auf Vorgabe - waehrend die Oberflaeche
    /// weiter den eingestellten Wert zeigt.
    #[test]
    fn stimmenpegel_werden_uebernommen() {
        let auf = probe();
        let mut gefunden: Vec<(usize, f32)> = befehle(&auf, 48_000.0)
            .iter()
            .filter_map(|x| match x {
                AudioBefehl::Seq(_, SeqBefehl::StimmeGain(s, f)) => Some((s.index(), *f)),
                _ => None,
            })
            .collect();
        // So viele, wie der neu gebaute Sequenzer haelt - nicht so viele, wie die Decke
        // zulaesst.
        let spuren = spuren_danach(&auf.seq);
        assert_eq!(gefunden.len(), spuren, "je Stimme genau ein Befehl");

        // Nach Index sortiert, damit die Reihenfolge in der Befehlsfolge
        // frei bleibt. Vollstaendig und je einmal - das ist die Zusicherung.
        gefunden.sort_by_key(|(i, _)| *i);
        let erwartet: Vec<(usize, f32)> = (0..spuren)
            .map(|i| {
                (
                    i,
                    crate::audio::stimme_faktor(auf.mischung.seq_stimme_gain_db[i]),
                )
            })
            .collect();
        assert_eq!(
            gefunden, erwartet,
            "alle Spuren muessen vollstaendig und je genau einmal kommen"
        );

        // Und die Kontrolle zur Zusicherung selbst: Streng steigende
        // Faktoren kann nur liefern, wer lauter verschiedene Stimmen
        // geschickt hat - die Dezibelwerte in `probe()` steigen ebenso.
        for i in 1..spuren {
            assert!(
                gefunden[i].1 > gefunden[i - 1].1,
                "Stimme {i} muss lauter sein als {}: {:?}",
                i - 1,
                gefunden
            );
        }

        // Und die harte Aussage zum Anschlag, ohne Schwelle.
        assert_eq!(
            crate::audio::stimme_faktor(-60.0),
            0.0,
            "ganz zugezogen heisst still"
        );
    }

    /// PFL, Cue/Master und Kopfhörerpegel überstehen einen Gerätewechsel.
    ///
    /// Nach dem Vorbild von `trim_wird_uebernommen`, und aus demselben Grund.
    #[test]
    fn cue_wird_uebernommen() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            b.iter()
                .any(|x| matches!(x, AudioBefehl::Pfl(d, true) if *d == DeckId::B)),
            "der PFL-Schalter von Deck B fehlt in der Befehlsfolge"
        );
        // Kontrolle: Deck A hat kein PFL, also darf auch keiner kommen.
        assert!(
            !b.iter()
                .any(|x| matches!(x, AudioBefehl::Pfl(d, _) if *d == DeckId::A)),
            "für ein Deck ohne PFL darf kein Befehl geschickt werden"
        );
        assert!(
            b.iter()
                .any(|x| matches!(x, AudioBefehl::CueMix(w) if (*w - 0.75).abs() < 1e-6)),
            "der Cue/Master-Regler fehlt"
        );
        // Geprüft wird der Faktor: Genau dort sitzt die Umrechnung.
        let erwartet = crate::audio::dsp::db_zu_linear(-12.0);
        assert!(
            b.iter()
                .any(|x| matches!(x, AudioBefehl::CuePegel(f) if (*f - erwartet).abs() < 1e-6)),
            "der Kopfhörerpegel fehlt (erwartet Faktor {erwartet})"
        );
    }

    /// Das Mithören überlebt den Neuaufbau. Der neue Mixer beginnt mit beiden Wegen aus und einem
    /// Vorverstärker auf null; die Oberfläche zeigt weiter, was der Spiegel führt. Die Probe steht auf „Anlage
    /// an, Kopfhörer aus, −12 dB“ — keine Vorgabe —, und beide Befehle müssen genau einmal kommen, der
    /// Vorverstärker vor den Wegen.
    #[test]
    fn das_mithoeren_ueberlebt_den_neuaufbau() {
        let gains = |b: &[AudioBefehl]| -> Vec<f32> {
            b.iter()
                .filter_map(|x| match x {
                    AudioBefehl::MikroGain(g) => Some(*g),
                    _ => None,
                })
                .collect()
        };
        let wege = |b: &[AudioBefehl]| -> Vec<(bool, bool)> {
            b.iter()
                .filter_map(|x| match x {
                    AudioBefehl::MikroWege { anlage, kopfhoerer } => Some((*anlage, *kopfhoerer)),
                    _ => None,
                })
                .collect()
        };

        let b = befehle(&probe(), 48_000.0);
        let erwartet = crate::audio::dsp::db_zu_linear(-12.0);
        let g = gains(&b);
        assert_eq!(g.len(), 1, "genau ein Vorverstärker-Befehl: {g:?}");
        assert!(
            (g[0] - erwartet).abs() < 1e-6,
            "der Vorverstärker steht auf dem Faktor von −12 dB ({erwartet}), nicht auf {}",
            g[0]
        );
        assert_eq!(wege(&b), vec![(true, false)], "Anlage an, Kopfhörer aus");
        let stelle_gain = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::MikroGain(_)))
            .expect("der Vorverstärker ist da");
        let stelle_wege = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::MikroWege { .. }))
            .expect("die Wege sind da");
        assert!(
            stelle_gain < stelle_wege,
            "der Vorverstärker kommt vor den Wegen"
        );

        // Kontrollfall: Die Vorgabe wird geschickt, auch wenn nichts abweicht.
        let mut vorgabe = probe();
        vorgabe.mithoeren = super::super::state::Mithoerwunsch::default();
        let b = befehle(&vorgabe, 48_000.0);
        let standard = crate::audio::dsp::db_zu_linear(crate::audio::MITHOEREN_START_DB);
        assert_eq!(
            wege(&b),
            vec![(false, false)],
            "alles aus ist auch ein Befehl"
        );
        let g = gains(&b);
        assert_eq!(g.len(), 1);
        assert!(
            (g[0] - standard).abs() < 1e-6,
            "der Vorverstärker auf der Vorgabe"
        );
    }

    #[test]
    fn crossfader_wird_als_gains_uebernommen() {
        // Ganz links heisst: A voll, B stumm. Die Kurve wird im Steuer-Pfad gerechnet, der
        // Callback bekommt fertige Gains.
        let b = befehle(&probe(), 48_000.0);
        let gains = b.iter().find_map(|x| match x {
            AudioBefehl::Crossfader { a, b } => Some((*a, *b)),
            _ => None,
        });
        let (a, bb) = gains.expect("kein Crossfader-Befehl");
        assert!(a > 0.99, "A sollte offen sein, war {a}");
        assert!(bb < 0.01, "B sollte zu sein, war {bb}");
    }

    /// Jeder je-Kanal-Zustand ist nach dem Neuaufbau wieder da.
    ///
    /// Die Einzeltests darüber prüfen je einen Wert an je einem Deck; keiner von ihnen
    /// merkt, wenn für Kanal 7 gar nichts kommt.
    ///
    /// Geprüft wird darum die Vollständigkeit über alle Kanäle: Jeder Kanal, den
    /// der Mixer führt, braucht von jeder Sorte je-Kanal-Befehl genau einen (beim EQ
    /// drei, je Band einen).
    #[test]
    fn jeder_je_kanal_zustand_ueberlebt_den_neuaufbau() {
        let b = befehle(&probe(), 48_000.0);
        // Welche Sorte je Kanal wie oft kommen muss. Der EQ dreimal, je Band einmal; alles
        // Andere genau einmal.
        const SORTEN: [(&str, usize); 8] = [
            ("DeckGainDb", 1),
            ("DeckTrimDb", 1),
            ("DeckSendGain", 1),
            ("DeckEqTrennung", 1),
            ("DeckEqGain", 3),
            ("DeckFilterTyp", 1),
            ("DeckFilter", 1),
            ("XfadeSeite", 1),
        ];

        // Einmal durch die Liste statt achtmal je Kanal: Das Ergebnis ist
        // dasselbe, und die Zuordnung „Befehl → Sorte" steht an einer
        // einzigen Stelle. Was keinem Kanal gehört (Master, Sequenzer,
        // Testton), fällt durch.
        let mut gezaehlt = std::collections::BTreeMap::<(usize, &str), usize>::new();
        for befehl in &b {
            let (deck, sorte) = match befehl {
                AudioBefehl::DeckGainDb(d, _) => (*d, "DeckGainDb"),
                AudioBefehl::DeckTrimDb(d, _) => (*d, "DeckTrimDb"),
                AudioBefehl::DeckSendGain(d, _) => (*d, "DeckSendGain"),
                AudioBefehl::DeckEqTrennung(d, _, _) => (*d, "DeckEqTrennung"),
                AudioBefehl::DeckEqGain(d, _, _) => (*d, "DeckEqGain"),
                AudioBefehl::DeckFilterTyp(d, _) => (*d, "DeckFilterTyp"),
                AudioBefehl::DeckFilter(d, _, _) => (*d, "DeckFilter"),
                AudioBefehl::XfadeSeite(d, _) => (*d, "XfadeSeite"),
                _ => continue,
            };
            *gezaehlt.entry((deck.index(), sorte)).or_default() += 1;
        }

        for deck in DeckId::alle() {
            for (sorte, erwartet) in SORTEN {
                let hat = gezaehlt
                    .get(&(deck.index(), sorte))
                    .copied()
                    .unwrap_or_default();
                assert_eq!(
                    hat,
                    erwartet,
                    "Kanal {} bekommt {sorte} {hat}-mal statt {erwartet}-mal",
                    deck.index()
                );
            }
        }

        // Und die Liste passt in den Ring. Die Reserve für das Anhalten gehört nicht der Wiederherstellung:
        // `sende_alle` verlangt `Befehle + Reserve` freie Plätze.
        let reserve = crate::audio::transport_reserve(crate::audio::BEFEHLSPUFFER);
        assert!(
            b.len() + 1 + reserve <= crate::audio::BEFEHLSPUFFER,
            "die Wiederherstellung samt Endmarke braucht {} Befehle, der Ring fasst {} und hält {} für das Anhalten frei",
            b.len() + 1,
            crate::audio::BEFEHLSPUFFER,
            reserve
        );
    }

    /// Die Crossfader-Seite je Kanal überlebt den Neuaufbau.
    ///
    /// Der Test darüber zählt nur, dass für jeden Kanal ein Befehl kommt. Dieser hier
    /// prüft, dass auch der richtige Wert darinsteht: Kanal 2 steht per Vorgabe auf
    /// „durch", in der Probe aber auf A.
    #[test]
    fn die_xfade_seite_kommt_mit_ihrem_wert() {
        use super::super::protocol::XfadeSeite;
        let b = befehle(&probe(), 48_000.0);
        let seite = |deck: DeckId| {
            b.iter().find_map(|x| match x {
                AudioBefehl::XfadeSeite(d, s) if *d == deck => Some(*s),
                _ => None,
            })
        };
        assert_eq!(seite(DeckId::A), Some(XfadeSeite::A));
        assert_eq!(seite(DeckId::B), Some(XfadeSeite::B));
        assert_eq!(
            seite(DeckId::neu(2).expect("Kanal 2")),
            Some(XfadeSeite::A),
            "Kanal 2 stand in der Probe auf A"
        );
        // Kontrolle: ein Kanal, der auf der Vorgabe steht, wird trotzdem
        // geschickt — sonst hinge die Wiederherstellung daran, dass der
        // neue Mixer dieselbe Vorgabe hat wie der alte.
        assert_eq!(
            seite(DeckId::neu(3).expect("Kanal 3")),
            Some(XfadeSeite::Durch)
        );
    }

    /// Die Form des Crossfaders überlebt den Neuaufbau.
    ///
    /// Kurvenwert, Totzone und Hamster gehen in die zwei Gains ein, die der Callback
    /// bekommt.
    ///
    /// Die zweite Zusicherung ist die Kontrolle: Die formlose Rechnung muss hier ein
    /// anderes Ergebnis liefern.
    #[test]
    fn die_crossfader_form_ueberlebt_den_neuaufbau() {
        let mut auf = probe();
        auf.mischung.crossfader = -0.5;
        auf.mischung.hamster = true;
        auf.mischung.cut_in = [0.1, 0.2];
        auf.mischung.kurve_wert = Some(0.25);

        let b = befehle(&auf, 48_000.0);
        let (a, bb) = b
            .iter()
            .find_map(|x| match x {
                AudioBefehl::Crossfader { a, b } => Some((*a, *b)),
                _ => None,
            })
            .expect("kein Crossfader-Befehl");

        let form = super::super::protocol::xfade_form(
            auf.mischung.kurve,
            auf.mischung.kurve_wert,
            auf.mischung.cut_in,
            auf.mischung.hamster,
        );
        let (soll_a, soll_b) = dsp::gains_form(auf.mischung.crossfader, form);
        assert!(
            (a - soll_a).abs() < 1e-6 && (bb - soll_b).abs() < 1e-6,
            "erwartet ({soll_a}, {soll_b}), bekam ({a}, {bb})"
        );

        let (ohne_a, ohne_b) = dsp::gains_form(
            auf.mischung.crossfader,
            dsp::Form::fest(auf.mischung.kurve.into()),
        );
        assert!(
            (a - ohne_a).abs() > 1e-6 || (bb - ohne_b).abs() > 1e-6,
            "die formlose Rechnung ergibt hier dasselbe — der Test belegt nichts"
        );
    }

    /// Der Effekt-Slot am Master überlebt den Neuaufbau.
    #[test]
    fn der_effekt_ueberlebt_den_neuaufbau() {
        let auf = probe();
        let b = befehle(&auf, 48_000.0);
        let gefunden = b
            .iter()
            .find(|x| matches!(x, AudioBefehl::EffektSetzen { .. }))
            .expect("kein Effekt-Befehl");
        // Wert für Wert dieselbe Umrechnung wie `setEffekt` — und zwar aus
        // derselben Funktion, nicht aus einer zweiten Kopie.
        let soll = auf.effekt.zu_befehl();
        assert_eq!(format!("{gefunden:?}"), format!("{soll:?}"));
        // Und die Kontrolle: Der Vorgabe-Slot ergäbe etwas anderes. Ohne
        // sie bestünde der Test auch dann, wenn `mischungsbefehle` einen
        // frisch gebauten Bericht statt des gemerkten schickte.
        let vorgabe = super::super::protocol::EffektBericht {
            typ: super::super::protocol::EffektWahl::Echo,
            send: 0.0,
            beats: 0.5,
            bpm: 128.0,
            laenge: 2.0,
            daempfung: 0.5,
        };
        assert_ne!(format!("{soll:?}"), format!("{:?}", vorgabe.zu_befehl()));
    }

    /// Jeder Zustand einer Stimme ist nach dem Neuaufbau wieder da.
    ///
    /// Das Gegenstück zu `jeder_je_kanal_zustand_ueberlebt_den_neuaufbau`, eine Ebene
    /// tiefer. Die Befehle, die zu einem Platz gehoeren.
    fn platz_abschnitt(b: &[AudioBefehl], platz: u8) -> Vec<&AudioBefehl> {
        let start = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(p)) if *p == platz))
            .unwrap_or_else(|| panic!("kein SeqPlatz({platz}) in der Folge"));
        b[start + 1..]
            .iter()
            .take_while(|x| !matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(_))))
            .collect()
    }

    #[test]
    fn jeder_stimmzustand_ueberlebt_den_neuaufbau() {
        let auf = probe();
        let alle = befehle(&auf, 48_000.0);
        // Der Abschnitt des bearbeiteten Platzes - dort liegt sein Muster.
        // Was nicht zu einem Platz gehoert (Kette, Rampe, Clip), wird
        // weiter unten in `alle` gesucht.
        let b = platz_abschnitt(&alle, auf.seq.platz);

        for stimme in Stimme::alle_bis(spuren_danach(&auf.seq)) {
            // Je Schritt eine Note und eine Anschlagstärke — vollständig,
            // nicht nur für gesetzte Schritte: Wer einen Schritt später
            // einschaltet, soll hören, was in der Zelle steht.
            let noten: Vec<(u8, u8)> = b
                .iter()
                .filter_map(|x| match x {
                    AudioBefehl::Seq(_, SeqBefehl::SchrittNote(s, schritt, note))
                        if *s == stimme =>
                    {
                        Some((*schritt, *note))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(noten.len(), SCHRITTE, "Stimme {stimme:?}: Schrittnoten");
            for (schritt, note) in noten {
                assert_eq!(
                    note,
                    auf.seq.noten_alle[usize::from(auf.seq.platz)][stimme.index()]
                        [usize::from(schritt)],
                    "Stimme {stimme:?}, Schritt {schritt}: falsche Note"
                );
            }

            let velo: Vec<(u8, u8)> = b
                .iter()
                .filter_map(|x| match x {
                    AudioBefehl::Seq(_, SeqBefehl::SchrittVelocity(s, schritt, wert))
                        if *s == stimme =>
                    {
                        Some((*schritt, *wert))
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(velo.len(), SCHRITTE, "Stimme {stimme:?}: Anschlagstärken");
            for (schritt, wert) in velo {
                assert_eq!(
                    wert,
                    auf.seq.velocity_alle[usize::from(auf.seq.platz)][stimme.index()]
                        [usize::from(schritt)],
                    "Stimme {stimme:?}, Schritt {schritt}: falsche Anschlagstärke"
                );
            }
        }

        // Die Notenlängen hängen am Schritt, nicht an der Stimme.
        let gates: Vec<(u8, u8)> = b
            .iter()
            .filter_map(|x| match x {
                AudioBefehl::Seq(_, SeqBefehl::SchrittGate(schritt, gate)) => {
                    Some((*schritt, *gate))
                }
                _ => None,
            })
            .collect();
        assert_eq!(gates.len(), SCHRITTE, "Notenlängen");
        for (schritt, gate) in gates {
            assert_eq!(
                gate,
                auf.seq.gates_alle[usize::from(auf.seq.platz)][usize::from(schritt)],
                "Schritt {schritt}"
            );
        }

        // Platz, Kette, Rampe, Clip - in der ganzen Folge: Sie gehoeren
        // keinem Platz, und der Abschnitt oben endet vor ihnen.
        assert!(
            alle.iter().any(
                |x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(p)) if *p == auf.seq.platz)
            ),
            "der bearbeitete Platz fehlt"
        );
        assert!(
            alle.iter().any(
                |x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::KettenLaenge(l)) if *l == auf.seq.ketten_laenge)
            ),
            "die Kettenlänge fehlt"
        );
        for (i, glied) in auf.seq.kette.iter().enumerate() {
            assert!(
                alle.iter().any(|x| matches!(
                    x,
                    AudioBefehl::Seq(_, SeqBefehl::Kettenglied(idx, platz, wdh))
                        if usize::from(*idx) == i && *platz == glied[0] && *wdh == glied[1]
                )),
                "Kettenglied {i} fehlt oder trägt andere Werte"
            );
        }
        assert!(
            alle.iter().any(|x| matches!(
                x,
                AudioBefehl::Seq(_, SeqBefehl::AutomationSetzen(a))
                    if a.an == auf.seq.automation_alle[usize::from(auf.seq.platz)].an
                        && a.start == auf.seq.automation_alle[usize::from(auf.seq.platz)].start
                        && a.laenge
                            == auf.seq.automation_alle[usize::from(auf.seq.platz)].laenge
            )),
            "die Rampe fehlt"
        );
        let clips: Vec<Stimme> = alle
            .iter()
            .filter_map(|x| match x {
                AudioBefehl::Seq(_, SeqBefehl::Clip(s, Some(_))) => Some(*s),
                _ => None,
            })
            .collect();
        assert_eq!(
            clips,
            vec![Stimme::Snare],
            "genau die eine Stimme mit Clip, und keine andere"
        );
    }

    /// Der Platz steht vor allem, was in ihn hineingeschrieben wird.
    ///
    /// `setze_schritt`, `setze_schritt_note`, `..._gate` und `..._velocity` schreiben
    /// alle nach `muster[self.bearbeitet]`. Kommt `SeqPlatz` später, landet der ganze
    /// Inhalt auf dem falschen Platz — und zwar lautlos, weil jeder einzelne Befehl für
    /// sich richtig ist.
    #[test]
    fn der_platz_kommt_vor_jedem_schritt() {
        let b = befehle(&probe(), 48_000.0);
        let platz = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(_))))
            .expect("kein SeqPlatz");
        let erster_inhalt = b
            .iter()
            .position(|x| {
                matches!(
                    x,
                    AudioBefehl::Seq(
                        _,
                        SeqBefehl::Schritt(..)
                            | SeqBefehl::SchrittNote(..)
                            | SeqBefehl::SchrittGate(..)
                            | SeqBefehl::SchrittVelocity(..)
                    )
                )
            })
            .expect("kein Schrittbefehl");
        assert!(
            platz < erster_inhalt,
            "SeqPlatz steht an {platz}, der erste Schrittbefehl schon an {erster_inhalt}"
        );

        // Und die Stimmenzahl steht vor dem Platz — eine Stimme, die die
        // neue Maschine noch nicht führt, nähme nichts entgegen.
        let zahl = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::StimmenZahl(_))))
            .expect("keine Stimmenzahl");
        assert!(zahl < platz, "Stimmenzahl an {zahl}, Platz an {platz}");
    }

    /// Auch der volle Beat passt in den Ring.
    ///
    /// Der vollständige Stapel samt Endmarke muss vor dem Handletausch angenommen
    /// werden. Bei Ablehnung bleibt der alte Stream.
    #[test]
    fn auch_die_volle_wiederherstellung_passt_in_den_ring() {
        let mut auf = probe();
        auf.mischung.aktive_kanaele = MAX_KANAELE as u8;
        auf.mischung.pfl = [true; MAX_KANAELE];
        auf.seq.stimmen = MAX_STIMMEN as u8;
        // Alle acht Plaetze voll: Der Hoechstfall ist achtmal so gross, und genau er
        // muss in den Ring passen.
        auf.seq.muster_alle = [[[true; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        auf.seq.ratchet_alle =
            [[[crate::audio::RATCHET_VORGABE + 1; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        auf.seq.choke = [1; MAX_STIMMEN];
        auf.seq.kette = (0..crate::audio::KETTE_MAX)
            .map(|i| [(i % crate::audio::SLOTS) as u8, 2])
            .collect();
        auf.seq.clips = std::array::from_fn(|_| Some(probe_clip()));
        auf.decks = std::array::from_fn(|_| DeckStand {
            track: Some(DeckWiederaufbauQuelle::Resident(probe_clip())),
            position: 1000,
            laeuft: true,
            pitch: 1.05,
            loop_an: true,
            loop_naht_sanft: false,
            loop_von: 0,
            loop_bis: 480,
            keylock: true,
            slip: None,
            transport_nummer: 0,
        });

        let n = befehle(&auf, 48_000.0).len() + 1; // Interne Wiederaufbau-Endmarke.
        // Mit der Reserve für das Anhalten gerechnet.
        let reserve = crate::audio::transport_reserve(crate::audio::BEFEHLSPUFFER);
        assert!(
            n + reserve <= crate::audio::BEFEHLSPUFFER,
            "der volle Beat braucht {n} Befehle, der Ring fasst {} und hält {reserve} für das Anhalten frei",
            crate::audio::BEFEHLSPUFFER
        );
        // Kontrolle zur Zeile darüber: Der Höchstfall muss auch wirklich
        // gross sein. Wäre `befehle` still auf eine Handvoll geschrumpft,
        // bestünde die Zusicherung oben, ohne etwas zu belegen.
        assert!(
            n > 600,
            "der Höchstfall ist mit {n} Befehlen verdächtig klein"
        );
        // Und die Spuren ab der siebzehnten sind wirklich dabei - kompakt, nicht
        // weggelassen.
        let kompakt = befehle(&auf, 48_000.0)
            .iter()
            .filter(|b| {
                matches!(
                    b,
                    AudioBefehl::Seq(_, SeqBefehl::SchrittReihe(s, _)) if s.index() >= 16
                )
            })
            .count();
        assert_eq!(
            kompakt,
            (MAX_STIMMEN - crate::audio::ALT_SPURBREITE) * crate::audio::SLOTS,
            "je Platz eine Schrittreihe für jede Spur ab der siebzehnten"
        );
    }

    /// Ab Spur 17 geht der Wiederaufbau kompakt — und verlustfrei.
    ///
    /// Ein Deck-Sequenzer mit 32 Spuren, auf Spur 20 und Spur 32 Schritte, Tonhöhen,
    /// Anschlagstärken und Ratschen, die alle von der Vorgabe abweichen und je Schritt
    /// verschieden sind. Die Folge trägt für diese Spuren keinen Einzelbefehl.
    #[test]
    fn ab_spur_siebzehn_geht_der_wiederaufbau_kompakt_und_verlustfrei() {
        let mut auf = probe();
        auf.deck_inhalt[DeckId::A.index()] = crate::server::protocol::Deckinhalt::Sequenzer;
        let mut seq = probe().seq;
        seq.stimmen = MAX_STIMMEN as u8;
        seq.platz = 0;
        let muster: [bool; SCHRITTE] = std::array::from_fn(|k| k % 3 != 1);
        let noten: [u8; SCHRITTE] = std::array::from_fn(|k| 30 + k as u8);
        let velocity: [u8; SCHRITTE] = std::array::from_fn(|k| 20 + 5 * k as u8);
        let ratchets: [u8; SCHRITTE] = std::array::from_fn(|k| 1 + (k % 4) as u8);
        for i in [19usize, 31] {
            seq.muster_alle[0][i] = muster;
            seq.noten_alle[0][i] = noten;
            seq.velocity_alle[0][i] = velocity;
            seq.ratchet_alle[0][i] = ratchets;
        }
        seq.muster_alle[0][Stimme::Snare.index()][7] = true;
        auf.seq_decks = vec![(DeckId::A, seq)];

        let alle = befehle(&auf, 48_000.0);
        let einzeln_ab_17 = alle.iter().any(|b| {
            matches!(
                b,
                AudioBefehl::Seq(
                    Seqadresse::Deck(_),
                    SeqBefehl::Schritt(s, ..)
                        | SeqBefehl::SchrittNote(s, ..)
                        | SeqBefehl::SchrittVelocity(s, ..)
                        | SeqBefehl::SchrittRatchet(s, ..)
                ) if s.index() >= crate::audio::ALT_SPURBREITE
            )
        });
        assert!(!einzeln_ab_17, "ab Spur 17 kein Einzelbefehl mehr");
        assert!(
            alle.iter().any(|b| matches!(
                b,
                AudioBefehl::Seq(
                    Seqadresse::Deck(_),
                    SeqBefehl::Schritt(s, 7, true)
                ) if *s == Stimme::Snare
            )),
            "Kontrolle: unter der Altbreite bleibt es beim Einzelbefehl"
        );

        let mut mixer = crate::audio::Mixer::neu(48_000.0);
        for b in alle {
            let _alt = mixer.befehl(b);
        }
        let neu = mixer
            .deck_sequenzer(DeckId::A)
            .expect("Deck A fuehrt wieder seinen Sequenzer");
        assert_eq!(neu.aktive_stimmen(), MAX_STIMMEN);
        for i in [19usize, 31] {
            let stimme = Stimme::von_index(i);
            let gelesen: [bool; SCHRITTE] = std::array::from_fn(|k| neu.schritt(stimme, k));
            assert_eq!(gelesen, muster, "Spur {}: Schritte", i + 1);
            assert_eq!(
                neu.schritt_noten_stimme(stimme),
                noten,
                "Spur {}: Noten",
                i + 1
            );
            assert_eq!(
                neu.schritt_velocity(stimme),
                velocity,
                "Spur {}: Anschlag",
                i + 1
            );
            assert_eq!(
                neu.schritt_ratchets(stimme),
                ratchets,
                "Spur {}: Ratschen",
                i + 1
            );
        }
    }

    /// Key-Lock überlebt den Neuaufbau.
    #[test]
    fn keylock_ueberlebt_den_neuaufbau() {
        let mut auf = probe();
        let stand = |keylock: bool| DeckStand {
            track: Some(DeckWiederaufbauQuelle::Resident(probe_clip())),
            position: 100,
            laeuft: false,
            pitch: 1.04,
            loop_an: false,
            loop_naht_sanft: false,
            loop_von: 0,
            loop_bis: 0,
            keylock,
            slip: None,
            transport_nummer: 0,
        };
        auf.decks[0] = stand(true);
        auf.decks[1] = stand(false);
        let alle = befehle(&auf, 48_000.0);
        let ort = |f: &dyn Fn(&AudioBefehl) -> bool| alle.iter().position(f);
        let (a, b) = (DeckId::A, DeckId::B);
        let key_a = ort(&|x| matches!(x, AudioBefehl::DeckKeylock(d, true) if *d == a));
        let pitch_a = ort(&|x| matches!(x, AudioBefehl::DeckPitch(d, _) if *d == a));
        assert!(key_a.is_some(), "Key-Lock fehlt im Wiederaufbau");
        assert!(key_a < pitch_a, "Key-Lock muss vor dem Pitch stehen");
        assert!(
            ort(&|x| matches!(x, AudioBefehl::DeckKeylock(d, _) if *d == b)).is_none(),
            "ein Deck ohne Key-Lock bekommt keinen Befehl"
        );
        // Kontrolle: Deck B kommt überhaupt vor (sein Pitch steht in der Folge).
        assert!(ort(&|x| matches!(x, AudioBefehl::DeckPitch(d, _) if *d == b)).is_some());
    }

    /// `keylock_ueberlebt_den_neuaufbau` belegt die Befehlsfolge; hier wird gehört, was sie in einem frischen Mixer tut.
    #[test]
    fn tempo_und_keylock_ueberstehen_den_neuaufbau_am_klang() {
        use crate::audio::Mixer;
        use crate::decode::TrackPuffer;

        const SR: u32 = 48_000;
        const BLOCK: usize = 480;
        const START: u64 = 48_000;
        /// Die Tonhöhe darf so weit neben der Erwartung liegen.
        const CENT_MAX: f64 = 5.0;
        /// Der Weg des Lesezeigers in einer Sekunde darf so weit neben `Tempo · Rate` liegen: zwei Sprünge des Dehners.
        const WEG_MAX: f64 = 1_024.0;

        fn ton(frames: usize) -> GeteilterTrack {
            let mut pcm = vec![0.0f32; frames * 2];
            for (i, rahmen) in pcm.chunks_mut(2).enumerate() {
                let w =
                    (0.5 * (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(SR)).sin()) as f32;
                rahmen[0] = w;
                rahmen[1] = w;
            }
            Arc::new(TrackPuffer::fuer_test(
                pcm.into_boxed_slice(),
                2,
                SR,
                frames,
            ))
        }

        /// Die Frequenz aus den steigenden Nulldurchgängen, linear interpoliert — über eine Sekunde weit unter einem Cent.
        fn frequenz(x: &[f32]) -> f64 {
            let mut erste = None;
            let mut letzte = 0.0f64;
            let mut zahl = 0usize;
            for (i, w) in x.windows(2).enumerate() {
                let (a, b) = (f64::from(w[0]), f64::from(w[1]));
                if a < 0.0 && b >= 0.0 {
                    let t = i as f64 + a / (a - b);
                    if erste.is_none() {
                        erste = Some(t);
                    }
                    letzte = t;
                    zahl += 1;
                }
            }
            let erste = erste.expect("der Ausgang hat Nulldurchgänge");
            (zahl - 1) as f64 * f64::from(SR) / (letzte - erste)
        }

        fn cent(ist: f64, soll: f64) -> f64 {
            1200.0 * (ist / soll).log2()
        }

        /// Der Neuaufbau eines Decks mit diesem Stand: die Frequenz am Ausgang (0,5 bis 1,5 s) und der Weg des
        /// Lesezeigers in dieser Sekunde.
        fn nach_dem_neuaufbau(keylock: bool, pitch: f64) -> (f64, f64) {
            let mut auf = probe();
            // Nur dieses eine Deck klingt: kein Beat, kein Hall am Master, kein zweiter Track.
            auf.seq.laeuft = false;
            auf.effekt.send = 0.0;
            let leer = || DeckStand {
                track: None,
                position: 0,
                laeuft: false,
                pitch: 1.0,
                loop_an: false,
                loop_naht_sanft: false,
                loop_von: 0,
                loop_bis: 0,
                keylock: false,
                slip: None,
                transport_nummer: 0,
            };
            auf.decks = std::array::from_fn(|_| leer());
            auf.decks[0] = DeckStand {
                track: Some(DeckWiederaufbauQuelle::Resident(ton(6 * SR as usize))),
                position: START,
                laeuft: true,
                pitch,
                keylock,
                ..leer()
            };
            let mut mixer = Mixer::neu(SR as f32);
            for b in befehle(&auf, SR as f32) {
                let verdraengt = mixer.befehl(b);
                assert!(verdraengt.is_none(), "hier wird kein Track verdraengt");
            }
            let mut aus = vec![0.0f32; BLOCK * 2];
            let mut links = Vec::with_capacity(SR as usize);
            let mut weg_von = 0u64;
            for block in 0..(3 * SR as usize / 2) / BLOCK {
                if block * BLOCK == SR as usize / 2 {
                    weg_von = mixer.deck(DeckId::A).position();
                }
                aus.fill(0.0);
                mixer.rendere(&mut aus, 2);
                if block * BLOCK >= SR as usize / 2 {
                    links.extend(aus.chunks(2).map(|f| f[0]));
                }
            }
            let weg = mixer.deck(DeckId::A).position() - weg_von;
            (frequenz(&links), weg as f64)
        }

        let soll_weg = 1.08 * f64::from(SR);
        // Key-Lock an, Tempo 1,08: die Tonhöhe der Quelle, der Weg 1,08 s je Sekunde.
        let (f, weg) = nach_dem_neuaufbau(true, 1.08);
        assert!(
            cent(f, 440.0).abs() <= CENT_MAX,
            "Key-Lock ging im Neuaufbau verloren: {f} Hz statt 440 Hz"
        );
        assert!(
            (weg - soll_weg).abs() <= WEG_MAX,
            "das Tempo ging im Neuaufbau verloren: {weg} statt {soll_weg} Frames je Sekunde"
        );
        // Key-Lock aus, Tempo 1,08: varispeed, also 475,2 Hz — auch das trägt der Neuaufbau.
        let (f_vari, weg_vari) = nach_dem_neuaufbau(false, 1.08);
        assert!(
            cent(f_vari, 440.0 * 1.08).abs() <= CENT_MAX,
            "Varispeed nach dem Neuaufbau: {f_vari} Hz statt 475,2 Hz"
        );
        assert!((weg_vari - soll_weg).abs() <= WEG_MAX, "Weg {weg_vari}");
        // Kontrollen: Der Melder sieht ein verlorenes Key-Lock (der varispeed gespielte Stand ist 133 Cent neben der
        // Erwartung mit Key-Lock) und ein verlorenes Tempo (Tempo 1,0 liest 3 840 Frames je Sekunde zu wenig).
        assert!(
            cent(f_vari, 440.0).abs() > CENT_MAX,
            "der Tonhöhenmelder sieht ein fehlendes Key-Lock nicht: {f_vari} Hz"
        );
        let (_, weg_eins) = nach_dem_neuaufbau(true, 1.0);
        assert!(
            (weg_eins - soll_weg).abs() > WEG_MAX,
            "der Tempomelder sieht ein verlorenes Tempo nicht: {weg_eins} Frames je Sekunde"
        );
    }

    #[test]
    fn slip_neuaufbau_traegt_die_ungewickelte_dateiuhr_vor_dem_play() {
        let mut auf = probe();
        auf.decks[0].track = Some(DeckWiederaufbauQuelle::Resident(probe_clip()));
        auf.decks[0].position = 3;
        auf.decks[0].slip = Some(17.5);
        auf.decks[0].laeuft = true;
        let alle = befehle(&auf, 44_100.0);
        let position = alle
            .iter()
            .position(|b| matches!(b, AudioBefehl::DeckSlipPosition(DeckId::A, f) if *f == 17.5))
            .unwrap();
        let play = alle
            .iter()
            .position(|b| matches!(b, AudioBefehl::DeckPlay(DeckId::A)))
            .unwrap();
        assert!(position < play);
        let mut mixer = crate::audio::Mixer::neu(44_100.0);
        for b in alle {
            let _alt = mixer.befehl(b);
        }
        assert_eq!(mixer.deck(DeckId::A).slip_position(), Some(17.5));
        assert_eq!(mixer.deck(DeckId::A).position(), 3);
    }

    /// Alle acht Plätze überleben den Neuaufbau.
    #[test]
    fn alle_acht_plaetze_ueberleben_den_neuaufbau() {
        let mut auf = probe();
        // Auf jeden Platz ein eigener, unverwechselbarer Schritt: Platz p
        // schlaegt auf Schritt p. Wer die Plaetze vertauscht oder alles in
        // einen schreibt, faellt damit auf.
        auf.seq.muster_alle = [[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        for platz in 0..crate::audio::SLOTS {
            auf.seq.muster_alle[platz][Stimme::Kick.index()][platz] = true;
        }
        let alle = befehle(&auf, 48_000.0);

        for platz in 0..crate::audio::SLOTS {
            let abschnitt = platz_abschnitt(&alle, platz as u8);
            let schritte: Vec<u8> = abschnitt
                .iter()
                .filter_map(|x| match x {
                    AudioBefehl::Seq(_, SeqBefehl::Schritt(s, schritt, true))
                        if *s == Stimme::Kick =>
                    {
                        Some(*schritt)
                    }
                    _ => None,
                })
                .collect();
            assert_eq!(
                schritte,
                vec![platz as u8],
                "Platz {platz}: der Schritt fehlt oder steht im falschen Abschnitt"
            );
        }

        // Die Kontrolle. Eine frische Vorlage statt einer Kopie: `Momentaufnahme` ist
        // nicht `Clone`, und sie dafuer abzuleiten waere eine Aenderung am Produktivcode
        // fuer einen Test.
        let mut ohne = probe();
        // Alles abraeumen, was einen Platz belegt - nicht nur die Muster.
        ohne.seq.muster_alle = [[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        ohne.seq.noten_alle = [[[36; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        ohne.seq.gates_alle = [[1; SCHRITTE]; crate::audio::SLOTS];
        ohne.seq.velocity_alle =
            [[[crate::audio::VELOCITY_VORGABE; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        ohne.seq.ratchet_alle =
            [[[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        ohne.seq.automation_alle = [crate::audio::Automation::default(); crate::audio::SLOTS];
        ohne.seq.muster_alle[5][Stimme::Kick.index()][5] = true;
        let ohne_liste = befehle(&ohne, 48_000.0);
        for platz in [0usize, 1, 2, 3, 4, 6, 7] {
            assert!(
                !ohne_liste
                    .iter()
                    .any(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(p)) if usize::from(*p) == platz)),
                "Platz {platz} steht in der Folge, obwohl er leer ist"
            );
        }
        // Und der eine belegte kommt sehr wohl - sonst maesse die
        // Kontrolle nur, dass gar nichts geschickt wird.
        assert_eq!(
            platz_abschnitt(&ohne_liste, 5)
                .iter()
                .filter(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Schritt(..))))
                .count(),
            1,
            "auch der bearbeitete Platz kommt nicht durch"
        );
    }

    /// Ein leerer Platz kostet nichts.
    ///
    /// Die Sparsamkeit, die den Ring rettet: Wer nie einen zweiten Platz
    /// angefasst hat, schickt weiterhin genau einen.
    #[test]
    fn eine_leere_kette_kostet_nichts() {
        let mut auf = probe();
        auf.seq.muster_alle = [[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        auf.seq.noten_alle = [[[36; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        auf.seq.gates_alle = [[1; SCHRITTE]; crate::audio::SLOTS];
        auf.seq.velocity_alle =
            [[[crate::audio::VELOCITY_VORGABE; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        auf.seq.ratchet_alle =
            [[[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS];
        auf.seq.automation_alle = [crate::audio::Automation::default(); crate::audio::SLOTS];

        let alle = befehle(&auf, 48_000.0);
        let plaetze = alle
            .iter()
            .filter(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(_))))
            .count();
        // Genau einer: der Abschluss auf den bearbeiteten Platz.
        assert_eq!(plaetze, 1, "ein leerer Sequenzer schickt zu viele Plaetze");

        // Die Kontrolle: Ein gesetzter Schritt, und es werden zwei.
        auf.seq.muster_alle[3][Stimme::Kick.index()][0] = true;
        let mit = befehle(&auf, 48_000.0)
            .iter()
            .filter(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(_))))
            .count();
        assert_eq!(mit, 2, "der belegte Platz kommt nicht dazu");
    }

    #[test]
    fn nur_gesetzte_schritte_werden_geschickt() {
        let auf = probe();
        let alle = befehle(&auf, 48_000.0);
        // Im bearbeiteten Platz: genau die zwei, die `probe()` setzt.
        let im_platz: Vec<_> = platz_abschnitt(&alle, auf.seq.platz)
            .into_iter()
            .filter(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Schritt(..))))
            .collect();
        assert_eq!(im_platz.len(), 2, "genau die zwei gesetzten Schritte");

        // Und im zweiten belegten Platz genau der eine. Ohne diese Zeile bewiese der Test
        // nicht, dass die anderen Plaetze ueberhaupt mitkommen.
        let im_zweiten: Vec<_> = platz_abschnitt(&alle, 2)
            .into_iter()
            .filter(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Schritt(..))))
            .collect();
        assert_eq!(im_zweiten.len(), 1, "der Schritt auf Platz 2");

        // Und die leeren Plaetze kommen gar nicht vor - ein leerer Platz
        // kostet nichts.
        for leer in [0u8, 1, 3, 4, 6, 7] {
            assert!(
                !alle
                    .iter()
                    .any(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Platz(p)) if *p == leer)),
                "der leere Platz {leer} steht in der Folge"
            );
        }
    }

    #[test]
    fn laufender_sequenzer_wird_wieder_gestartet() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            b.iter()
                .any(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Start)))
        );
        // Und das Tempo steht vor dem Start — sonst liefe er kurz mit der Vorgabe.
        let pos_bpm = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Bpm(_))))
            .expect("kein Tempo");
        let pos_start = b
            .iter()
            .position(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Start)))
            .expect("kein Start");
        assert!(pos_bpm < pos_start, "das Tempo muss vor dem Start stehen");
    }

    #[test]
    fn leeres_deck_erzeugt_keine_deckbefehle() {
        let b = befehle(&probe(), 48_000.0);
        assert!(
            !b.iter()
                .any(|x| matches!(x, AudioBefehl::DeckLade(..) | AudioBefehl::DeckPlay(..))),
            "ohne Track darf nichts geladen oder gestartet werden"
        );
    }

    #[test]
    fn stiller_sequenzer_wird_nicht_gestartet() {
        let mut auf = probe();
        auf.seq.laeuft = false;
        let b = befehle(&auf, 48_000.0);
        assert!(
            !b.iter()
                .any(|x| matches!(x, AudioBefehl::Seq(_, SeqBefehl::Start)))
        );
    }

    /// Die Kanalzahl steht vorn in der Befehlsfolge.
    ///
    /// Die billige Hälfte der Zusicherung: Sie sagt nur, dass der Befehl da
    /// ist und vor allem Übrigen steht. Ob er wirkt, misst der Test darunter
    /// am Ton — dieser hier macht dessen Fehlschlag lesbar.
    #[test]
    fn die_kanalzahl_steht_vorn() {
        let mut auf = probe();
        auf.mischung.aktive_kanaele = 8;
        let b = befehle(&auf, 48_000.0);
        assert!(
            matches!(b.first(), Some(AudioBefehl::KanaeleSetzen(8))),
            "die Kanalzahl muss der erste Befehl sein, war {:?}",
            b.first()
        );
    }

    /// Nach einem Neuaufbau laufen auch die Kanäle ab dem dritten weiter.
    ///
    /// Ein frischer `Mixer` beginnt bei zwei Kanälen; der Neuaufbau muss die Zahl
    /// nachziehen.
    #[test]
    fn nach_dem_neuaufbau_laufen_auch_die_kanaele_ab_dem_dritten() {
        use crate::audio::Mixer;
        use crate::decode::TrackPuffer;

        const SR: f32 = 48_000.0;
        /// Zwei Kanäle am Gerät — der Ausgang, nicht das Pult.
        const AUS: usize = 2;
        /// Die Blockgrösse in Frames.
        const BLOCK: usize = 480;
        /// Eine halbe Sekunde. Der Track ist doppelt so lang, damit kein
        /// Deck ans Ende läuft.
        const FRAMES: usize = 24_000;

        /// Ein Gleichwert: Davon liefert ein stehender Abspielkopf dasselbe
        /// wie ein laufender.
        fn dauerton(frames: usize) -> GeteilterTrack {
            Arc::new(TrackPuffer::fuer_test(
                vec![0.1f32; frames * 2].into_boxed_slice(),
                2,
                48_000,
                frames,
            ))
        }

        /// Ein Ton, der sich ändert — 1 kHz. Nur ein laufender Abspielkopf
        /// gibt ihn wechselnd zurück.
        fn wechselton(frames: usize) -> GeteilterTrack {
            let mut pcm = vec![0.0f32; frames * 2];
            for (i, rahmen) in pcm.chunks_mut(2).enumerate() {
                let w = (std::f32::consts::TAU * 1000.0 * i as f32 / 48_000.0).sin() * 0.2;
                rahmen[0] = w;
                rahmen[1] = w;
            }
            Arc::new(TrackPuffer::fuer_test(
                pcm.into_boxed_slice(),
                2,
                48_000,
                frames,
            ))
        }

        let c = DeckId::neu(2).expect("den dritten Kanal gibt es");
        let p = DeckId::neu(MAX_KANAELE as u8 - 1).expect("den letzten Kanal gibt es");
        let vier = [DeckId::A, DeckId::B, c, p];

        // Ein eigener Stand statt `probe()`: Dort läuft der Sequenzer und
        // der Crossfader steht ganz auf A. Beides brächte Ton ins Bild, der
        // nicht von den Decks kommt — und dann bewiese ein Ausschlag nichts.
        let mut auf = Momentaufnahme {
            effektfolgen: Vec::new(),
            deck_inhalt: [crate::server::protocol::Deckinhalt::Track; MAX_KANAELE],
            mischung: Mischung::default(),
            // Alle Slots umgangen: Dieser Test hoert auf die Kanaele, und
            // ein Effekt braechte Ton ins Bild, der nicht vom Deck kommt.
            kanal_effekte: [super::super::protocol::KanalEffektBericht::default(); MAX_KANAELE],
            mithoeren: super::super::state::Mithoerwunsch::default(),
            seq: SeqInhalt {
                spielweisen: [super::super::state::SeqSpielstand::default(); MAX_STIMMEN],
                laeuft: false,
                bpm: 120.0,
                note: 60,
                groove: crate::server::Groove::default(),
                choke: [0; MAX_STIMMEN],
                // Die Vorgabe: Dieser Test hoert auf die Decks, und ein abweichender Klang
                // braechte Ton ins Bild, der nicht von ihnen kommt - derselbe Grund wie beim
                // stummen Effekt-Slot.
                klang: std::array::from_fn(crate::audio::Klangart::vorgabe),
                klang_param: [crate::audio::KlangParam::vorgaben(); MAX_STIMMEN],
                muster_alle: [[[false; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
                noten_alle: [[[36; SCHRITTE]; MAX_STIMMEN]; crate::audio::SLOTS],
                gates_alle: [[1; SCHRITTE]; crate::audio::SLOTS],
                velocity_alle: [[[crate::audio::VELOCITY_VORGABE; SCHRITTE]; MAX_STIMMEN];
                    crate::audio::SLOTS],
                ratchet_alle: [[[crate::audio::RATCHET_VORGABE; SCHRITTE]; MAX_STIMMEN];
                    crate::audio::SLOTS],
                automation_alle: [crate::audio::Automation::default(); crate::audio::SLOTS],
                stimmen: 4,
                // Der Sequenzer steht in diesem Test auf seinen Vorgaben: Er
                // hört auf die Kanäle, und ein Beat brächte Ton ins Bild, der
                // nicht von den Decks kommt. Die Werte sind darum genau die
                // eines frischen Sequenzers.
                platz: 0,
                ketten_laenge: 0,
                kette: Vec::new(),
                clips: [const { None }; MAX_STIMMEN],
                geraete: Vec::new(),
                busse: None,
                kanalzug: Default::default(),
            },
            // Kein Deck steht auf Sequenzer - die Tests, die das
            // brauchen, setzen es selbst.
            seq_decks: Vec::new(),
            ton_an: false,
            mono_vorschau: false,
            // Der Effekt-Slot auf seiner Vorgabe: Send 0, also stumm. Dieser
            // Test hört auf die Kanäle, und ein mitlaufender Hall brächte
            // Ton ins Bild, der nicht von den Decks kommt.
            effekt: super::super::protocol::EffektBericht {
                typ: super::super::protocol::EffektWahl::Echo,
                send: 0.0,
                beats: 0.5,
                bpm: 128.0,
                laenge: 2.0,
                daempfung: 0.5,
            },
            decks: std::array::from_fn(|_| DeckStand {
                track: None,
                position: 0,
                laeuft: false,
                pitch: 1.0,
                loop_an: false,
                loop_naht_sanft: false,
                loop_von: 0,
                loop_bis: 0,
                keylock: false,
                slip: None,
                transport_nummer: 0,
            }),
        };
        auf.mischung.aktive_kanaele = MAX_KANAELE as u8;
        auf.mischung.master_gain_db = 0.0;
        for (nr, d) in vier.into_iter().enumerate() {
            auf.mischung.deck_gain_db[d.index()] = 0.0;
            auf.decks[d.index()] = DeckStand {
                // Die ersten beiden tragen den Gleichwert, die zwei darüber
                // den wechselnden Ton.
                track: Some(DeckWiederaufbauQuelle::Resident(if nr < 2 {
                    dauerton(FRAMES * 2)
                } else {
                    wechselton(FRAMES * 2)
                })),
                position: 0,
                laeuft: true,
                pitch: 1.0,
                loop_an: false,
                loop_naht_sanft: false,
                loop_von: 0,
                loop_bis: 0,
                keylock: false,
                slip: None,
                transport_nummer: 0,
            };
        }

        // Der neue Stream: ein frischer Mixer, der nichts weiss.
        let mut mixer = Mixer::neu(SR);
        for b in befehle(&auf, 48_000.0) {
            let verdraengt = mixer.befehl(b);
            assert!(verdraengt.is_none(), "hier wird kein Track verdraengt");
        }

        // Blockweise wie die Soundkarte: Was einmal je Block läuft — Rampen,
        // Denormal-Säuberung, `alles_ruht` —, läuft dann auch hier so.
        let mut aus = vec![0.0f32; BLOCK * AUS];
        let mut spur = Vec::with_capacity(FRAMES * AUS);
        for _ in 0..(FRAMES / BLOCK) {
            aus.fill(0.0);
            mixer.rendere(&mut aus, AUS);
            spur.extend_from_slice(&aus);
        }

        for d in vier {
            let pos = mixer.deck(d).position();
            assert!(
                pos + BLOCK as u64 >= FRAMES as u64,
                "Kanal {} steht nach {FRAMES} Frames bei {pos}",
                d.nummer()
            );
        }

        let spaet = &spur[spur.len() / 2..];
        let hoch = spaet.iter().copied().fold(f32::MIN, f32::max);
        let tief = spaet.iter().copied().fold(f32::MAX, f32::min);
        assert!(
            hoch - tief > 0.2,
            "Kanal 3 und Kanal 16 muessen zu hoeren sein: Ausschlag {} \
             (hoch {hoch}, tief {tief})",
            hoch - tief
        );
    }

    /// Prüfung der wirklichen frischen Momentaufnahme vor dem Handlewechsel,
    /// einschließlich neu geladener globaler und Deckquellen nach dem await.
    #[tokio::test]
    async fn sampler_vorergebnis_laesst_keine_unvorbereitete_frische_quelle_durch() {
        use crate::decode::TrackPuffer;
        use crate::ressourcen::{Jobklasse, Quellschluessel};
        async fn vorbereitet(
            b: &crate::ressourcen::broker::Laufzeitbroker,
            index: usize,
            min: u32,
        ) -> GeteilterTrack {
            let key = super::super::sampler_broker::source_key(
                Quellschluessel {
                    algorithmus: "geraetewechsel-source-test".into(),
                    fingerprint: format!("{index}"),
                    decoder_revision: 1,
                },
                0,
                min,
            );
            let loan = super::super::sampler_broker::quelle(
                b,
                Jobklasse::HoerbaresVorladen,
                key,
                None,
                min,
                super::super::sampler_broker::Quellreserve {
                    original_pcm_max: 8192,
                    decoder_arbeit_max: 0,
                },
                move |_| {
                    Ok(TrackPuffer::aus_samples(
                        vec![0.2f32; 2048].into_boxed_slice(),
                        2,
                        48_000,
                        1024,
                    ))
                },
            )
            .await
            .unwrap();
            TrackPuffer::aus_sampler_leihe(loan)
        }
        let broker = crate::ressourcen::broker::Laufzeitbroker::speicherschonend();
        let old = vorbereitet(&broker, 1, 96_000).await;
        let neu = super::super::sampler_broker::fuer_rate(&broker, Arc::clone(&old), 48_000, None)
            .await
            .unwrap();
        let weak_old = Arc::downgrade(&old);
        let weak_neu = Arc::downgrade(&neu);
        let mut stand = probe();
        stand.seq.clips = [const { None }; MAX_STIMMEN];
        stand.seq.clips[0] = Some(Arc::clone(&old));
        stand.seq_decks.clear();
        assert!(
            ClipWandlungen::leer().pruefe(&stand, 48_000).is_err(),
            "unvorbereitet ist kein erfolgreicher Fallback"
        );
        let wandlungen = ClipWandlungen(vec![(old, neu)]);
        assert!(wandlungen.pruefe(&stand, 48_000).is_ok());
        let spaet = vorbereitet(&broker, 2, 96_000).await;
        let weak_spaet = Arc::downgrade(&spaet);
        stand.seq.clips[0] = Some(Arc::clone(&spaet));
        assert!(
            wandlungen.pruefe(&stand, 48_000).is_err(),
            "alter Vorergebniszeiger darf neue globale Quelle nicht vertreten"
        );
        stand.seq.clips = [const { None }; MAX_STIMMEN];
        let mut deck = probe().seq;
        deck.clips = [const { None }; MAX_STIMMEN];
        deck.clips[0] = Some(spaet);
        stand.seq_decks.push((DeckId::A, deck));
        assert!(
            wandlungen.pruefe(&stand, 48_000).is_err(),
            "auch frische Deckquelle wird vor Tausch geprüft"
        );
        let frisch = vorbereitet(&broker, 3, 48_000).await;
        let weak_frisch = Arc::downgrade(&frisch);
        stand.seq_decks[0].1.clips[0] = Some(frisch);
        assert!(
            wandlungen.pruefe(&stand, 48_000).is_ok(),
            "neue schon passende Quelle braucht keinen fremden Vorergebniszeiger"
        );
        let resident = broker.cachebilanz();
        let arbeit = broker.haushalt().bilanz();
        assert!(resident.bytes > 0, "Source- und Bankleihen leben noch");
        assert_eq!(arbeit.bytes_resident, resident.bytes);
        assert_eq!(
            arbeit.bytes_belegt.checked_sub(arbeit.bytes_resident),
            Some(0)
        );
        drop(stand);
        drop(wandlungen);
        assert!(
            [weak_old, weak_neu, weak_spaet, weak_frisch]
                .into_iter()
                .all(|p| p.upgrade().is_none()),
            "kein Track-/Source-Leihenzyklus nach Ende aller Verbraucher"
        );
        // Der Arbeiter gibt seine Leihe erst nach seiner Antwort zurück; auf einem vollen Rechner dauert das.
        for _ in 0..400 {
            broker.haushalt().cache().unbenutzte_entfernen();
            if broker.cachebilanz().bytes == 0 {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        assert_eq!(broker.cachebilanz().bytes, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_resident, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
    }

    /// Ein Neuaufbau bringt die Gerätewerte mit — ein `GeraetSatz` hinter dem `Klang`
    /// der Gerätestimme, mit Werten, Pegel und Saat aus dem Vergleichsstand des
    /// Folgers.
    #[test]
    fn die_geraetewerte_ueberleben_den_neuaufbau() {
        use crate::audio::geraete::{GeraeteEintrag, GeraeteStimme};
        let mut werte = crate::audio::geraete::vorgaben(GeraeteStimme::AcidLadder);
        werte[1] = 0.42;
        let charon = super::super::ws::seq_klangladen::Geraeteklang {
            eintrag: GeraeteEintrag {
                stimme: Stimme::von_index(4),
                art: GeraeteStimme::AcidLadder,
                werte,
                pegel_db: Some(-14.0),
                saat: 7,
            },
            geraet: Some("geraet:charon".into()),
            spur: crate::projekt::ObjectId("track:charon".into()),
        };
        let ist_satz = |x: &AudioBefehl| {
            matches!(
                x,
                AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::GeraetSatz(_))
            )
        };
        let mut auf = probe();
        auf.seq.klang[4] = crate::audio::Klangart::Geraet(GeraeteStimme::AcidLadder);
        auf.seq.geraete = vec![charon.clone()];
        let b = befehle(&auf, 48_000.0);
        let klang = b
            .iter()
            .position(|x| {
                matches!(
                    x,
                    AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Klang(s, _)) if s.index() == 4
                )
            })
            .expect("der Klang der Gerätestimme");
        let saetze: Vec<usize> = b
            .iter()
            .enumerate()
            .filter(|(_, x)| ist_satz(x))
            .map(|(i, _)| i)
            .collect();
        assert_eq!(saetze.len(), 1, "ein Gerät, ein Satz");
        assert!(saetze[0] > klang, "der Satz kommt hinter dem Klang");
        let AudioBefehl::Seq(_, SeqBefehl::GeraetSatz(satz)) = &b[saetze[0]] else {
            panic!("Satz");
        };
        assert_eq!(satz.gueltige(), &[charon.eintrag][..]);
        // Kontrolle: ohne gemerkte Gerätestimme kein Satz.
        auf.seq.geraete.clear();
        assert!(!befehle(&auf, 48_000.0).iter().any(ist_satz));
        auf.seq.geraete = vec![charon.clone()];
        auf.seq.klang[4] = crate::audio::Klangart::Acid;
        assert!(!befehle(&auf, 48_000.0).iter().any(ist_satz));

        // Die Momentaufnahme liest den Vergleichsstand des Folgers.
        let (griff, _rx) = crate::audio::AudioHandle::fuer_reglermessung_test(4_096, 100);
        let state = AppState::mit_audio("127.0.0.1:1", Some(griff), None, true).unwrap();
        assert!(momentaufnahme(&state).unwrap().seq.geraete.is_empty());
        state.geraete_folger.merke_geladen(0, vec![charon.clone()]);
        assert_eq!(momentaufnahme(&state).unwrap().seq.geraete, vec![charon]);
    }
}
