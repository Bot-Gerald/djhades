//! Begrenzter PCM-Vorhalt fuer die produktiven Decks.
//!
//! Der Audiocallback erhaelt nur unveraenderliche Momentaufnahmen bereits
//! dekodierter Bloecke. Datei-I/O, Brokerwarten und der Austausch alter
//! Leihen bleiben auf diesem Steuerpfad. Ein Lauf gehoert genau zu einer
//! Deckgeneration; sobald Laden, Entladen oder Kanalabbau eine neuere
//! Generation setzt, beendet sich seine Pumpe selbst.

use std::future::Future;
use std::mem::size_of;
use std::path::PathBuf;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use tokio::sync::Notify;
use tracing::{debug, warn};

use crate::commands::AudioBefehl;
use crate::deck::{DeckId, DeckStreamQuelle};
use crate::ressourcen::broker::{Brokerfehler, Erzeugt, Laufzeitbroker};
use crate::ressourcen::pcm_stream::{
    Blockwunsch, Framebereich, PCM_BLOCK_FRAMES, PCM_STREAM_DECODER_REVISION, PcmQuelle,
    StreamVorhalt, StreamZaehler, VORHALTE_SLOTS, Vorhalteplan, block_anfordern,
    block_hat_sofort_platz, vorrat_frames,
};
use crate::ressourcen::quellanker::Quellanker;
use crate::ressourcen::wellenfenster::{ANALYSE_FENSTER_FRAMES_MAX, analyse_fenster};
use crate::ressourcen::wellenfenster::{GerechneteWellenform, Pyramidenanfrage, hwp_gesamt_in_hwf};
use crate::ressourcen::{
    Ablehnung, Absicht, Bedarf, Jobklasse, Ressourcenart, Ressourcenschluessel,
};

use super::state::AppState;

const MIB: u64 = 1024 * 1024;
const QUELLENPROBE_ARBEIT_MAX_BYTES: u64 = 48 * MIB;
const QUELLENPROBE_ERGEBNIS_MAX_BYTES: u64 = 128 * 1024;
const ANALYSE_ARBEIT_MAX_BYTES: u64 = 96 * MIB;
const ANALYSE_ERGEBNIS_MAX_BYTES: u64 = 4096;
const QUELLENPROBE_REVISION: u32 = 1;
/// Aendert sich das Fenster, aendert sich die Revision: Sonst reichte der
/// Broker-Cache Ergebnisse des vorigen Fensters unter demselben Schluessel weiter
/// aus.
const ANALYSE_REVISION: u32 = 2;

/// Soviel Zeit sieht die Analyse beim Laden. Gedeckelt durch
/// `ANALYSE_FENSTER_FRAMES_MAX`, damit die Speicherspitze bei 32,96 MiB bleibt,
/// egal ob die Datei 44,1 oder 192 kHz hat.
const ANALYSE_FENSTER_SEKUNDEN: u64 = 90;
const DECK_WELLENSPALTEN_MAX: u32 = 100_000;
const KAPAZITAETSFRIST: Duration = Duration::from_secs(30);
const KAPAZITAETSPAUSE: Duration = Duration::from_millis(25);
const ABBRUCH_POLL: Duration = Duration::from_millis(10);

/// Wartet auf einen Brokerverbraucher und beobachtet zugleich dessen lokale
/// Nutzerabsicht. Wird nur dieser Aufrufer überholt, fällt seine Brokerfuture
/// und damit ihre `Anfragewache`; ein geteilter Produzent läuft für andere
/// Verbraucher weiter. War er der letzte, setzt der Broker den kooperativen
/// Abbruch im `Laufschein`.
pub(super) async fn warte_mit_abbruch<T, Z, F>(
    zukunft: Z,
    soll_abbrechen: &F,
) -> Result<T, Brokerfehler>
where
    Z: Future<Output = Result<T, Brokerfehler>>,
    F: Fn() -> bool,
{
    tokio::pin!(zukunft);
    loop {
        tokio::select! {
            ergebnis = &mut zukunft => {
                return if soll_abbrechen() {
                    Err(Brokerfehler::Abgebrochen)
                } else {
                    ergebnis
                };
            }
            _ = tokio::time::sleep(ABBRUCH_POLL) => {
                if soll_abbrechen() {
                    return Err(Brokerfehler::Abgebrochen);
                }
            }
        }
    }
}

fn kapazitaetsfehler(fehler: &Brokerfehler) -> bool {
    matches!(
        fehler,
        Brokerfehler::Abgewiesen(
            Ablehnung::WarteschlangeVoll
                | Ablehnung::KlassenwarteschlangeVoll
                | Ablehnung::VerbraucherlisteVoll
        )
    )
}

/// Ein Block, den der Broker nicht annimmt, weil kein Platz da ist — die
/// Warteschlange voll oder, bei vielen Decks, der Cache: Sechzehn Decks halten je
/// sechs Blöcke gepinnt (96 der 128 Plätze), dazu die Fenster, die der Callback noch
/// nicht zurückgegeben hat. Das ist kein Fehler der Quelle, und die Pins gehen binnen
/// Millisekunden zurück; als Quellenfehler behandelt, ruhte der Block 50, 100, 200
/// und 250 ms.
fn block_voll(fehler: &Brokerfehler) -> bool {
    kapazitaetsfehler(fehler)
        || matches!(
            fehler,
            Brokerfehler::Cache(crate::ressourcen::CacheAblehnung::VollGepinnt)
        )
}

async fn kapazitaetspause_mit_abbruch<F>(
    soll_abbrechen: &F,
    frist: tokio::time::Instant,
) -> Result<(), Brokerfehler>
where
    F: Fn() -> bool,
{
    let bis = (tokio::time::Instant::now() + KAPAZITAETSPAUSE).min(frist);
    tokio::time::sleep_until(bis).await;
    if soll_abbrechen() {
        Err(Brokerfehler::Abgebrochen)
    } else {
        Ok(())
    }
}

/// Oeffnet und vermisst eine Quelle im globalen Broker. Insbesondere der
/// paketweise VBR-Laengenfallback bleibt damit CPU-/I/O-budgetiert und wird
/// durch die naechste Ladeabsicht desselben Decks kooperativ beendet.
pub(super) async fn quelle_anfordern(
    state: &Arc<AppState>,
    deck: DeckId,
    generation: u64,
    pfad: PathBuf,
) -> Result<PcmQuelle, Brokerfehler> {
    let zustand = Arc::clone(state);
    let (quelle, anker) = quelle_gehalten_anfordern(
        state,
        pfad,
        Jobklasse::HoerbaresVorladen,
        Some(ladeabsicht(deck, generation, 1)),
        move || zustand.deck_generation(deck) != generation,
    )
    .await?;
    // Die Lease dieser Ladegeneration gehoert dem Deck. Die Quelle, die der
    // Zwischenspeicher haelt, traegt nie eine; diese Kopie haengt am `DeckStreamStand`
    // und stirbt mit ihm.
    Ok(quelle.mit_anker(anker))
}

/// Gemeinsame Quellenprobe fuer Hintergrundanalyse und Stapel: wie
/// [`quelle_gehalten_anfordern`], ohne die Lease zu behalten — sie wird mit
/// der Rueckkehr losgelassen. Wer danach Quellbytes liest (die Analyse), nimmt
/// fuer seine Arbeit eine eigene (`analyse_anfordern_mit_abbruch`).
pub(super) async fn quelle_anfordern_mit_abbruch<F>(
    state: &Arc<AppState>,
    pfad: PathBuf,
    klasse: Jobklasse,
    absicht: Option<Absicht>,
    soll_abbrechen: F,
) -> Result<PcmQuelle, Brokerfehler>
where
    F: Fn() -> bool + Clone + Send + 'static,
{
    quelle_gehalten_anfordern(state, pfad, klasse, absicht, soll_abbrechen)
        .await
        .map(|(quelle, _lease)| quelle)
}

/// Gemeinsame Quellenprobe fuer Decks und Hintergrundanalyse, unter der Lease:
/// Zuerst haelt der Broker die Datei und bestimmt ihre Fassung unter dem Griff
/// (`Laufzeitbroker::quelle_halten`, im budgetierten Worker, mit Wiederholung bei
/// einem fremden Schreiber und `Brokerfehler::QuelleBelegt` danach); anschliessend
/// ist der daraus gebildete Ressourcenschluessel fuer alle Verbraucher identisch,
/// und die Quellenprobe liest die Bytes ueber denselben Griff. Zurueck kommt
/// die Quelle (ohne Griff, wie der Zwischenspeicher sie haelt) und die Lease, die
/// der Aufrufer behaelt, solange er die Datei braucht.
///
/// `soll_abbrechen` wird sowohl beim VBR-Paketlauf als auch vor und nach der
/// Arbeit geprueft.
pub(super) async fn quelle_gehalten_anfordern<F>(
    state: &Arc<AppState>,
    pfad: PathBuf,
    klasse: Jobklasse,
    absicht: Option<Absicht>,
    soll_abbrechen: F,
) -> Result<(PcmQuelle, Arc<Quellanker>), Brokerfehler>
where
    F: Fn() -> bool + Clone + Send + 'static,
{
    quelle_gehalten_erwartet_anfordern(state, pfad, klasse, absicht, None, soll_abbrechen)
        .await
        .map_err(super::wellen::QuellenauftragFehler::in_broker)
}

pub(super) async fn quelle_gehalten_erwartet_anfordern<F>(
    state: &Arc<AppState>,
    pfad: PathBuf,
    klasse: Jobklasse,
    absicht: Option<Absicht>,
    erwartete_fassung: Option<&str>,
    soll_abbrechen: F,
) -> Result<(PcmQuelle, Arc<Quellanker>), super::wellen::QuellenauftragFehler>
where
    F: Fn() -> bool + Clone + Send + 'static,
{
    let broker = state.ressourcen();
    if soll_abbrechen() {
        return Err(Brokerfehler::Abgebrochen.into());
    }
    // Beide Stufen teilen dieselbe Frist. So kann weder eine volle
    // Haltungs- noch eine volle Quelleninfo-Klasse einen äußeren Retry
    // nochmals für weitere 30 Sekunden vervielfachen.
    let kapazitaetsfrist = tokio::time::Instant::now() + KAPAZITAETSFRIST;
    let haltung = loop {
        // Der Abbruch kommt auch mitten im Hash an: `warte_mit_abbruch` laesst die
        // Future fallen, und die Wache des Broker-Jobs bricht ihn zwischen den
        // Stuecken ab.
        let ergebnis =
            warte_mit_abbruch(broker.quelle_halten(&pfad, klasse), &soll_abbrechen).await;
        match ergebnis {
            Ok(haltung) => break Ok(haltung),
            Err(fehler)
                if kapazitaetsfehler(&fehler) && tokio::time::Instant::now() < kapazitaetsfrist =>
            {
                kapazitaetspause_mit_abbruch(&soll_abbrechen, kapazitaetsfrist).await?;
                if tokio::time::Instant::now() >= kapazitaetsfrist {
                    break Err(fehler);
                }
            }
            anderes => break anderes,
        }
    };
    if soll_abbrechen() {
        return Err(Brokerfehler::Abgebrochen.into());
    }
    let haltung = haltung?;
    let fassung = haltung.fassung().clone();
    super::wellen::pruefe_quellenfassung(&fassung, erwartete_fassung)?;
    let quellschluessel = fassung
        .quellschluessel(PCM_STREAM_DECODER_REVISION)
        .map_err(arbeitsfehler)?;
    let bedarf = Bedarf {
        klasse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: QUELLENPROBE_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: QUELLENPROBE_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle: quellschluessel,
            art: Ressourcenart::Quelleninfo,
            verfahrens_revision: QUELLENPROBE_REVISION,
            parameter_digest: 0,
        }),
        absicht,
    };
    loop {
        let unter_der_lease = haltung.clone();
        let anfrage = broker.anfordern(bedarf.clone(), move |schein| {
            // Der Produzent kann mehrere Decks oder Analyseauftraege
            // bedienen. Nur der Broker weiss, ob wirklich der letzte
            // Verbraucher gegangen ist; eine lokale Deckgeneration darf
            // die gemeinsam genutzte Arbeit deshalb nicht abbrechen.
            let mut abbrechen = || schein.soll_abbrechen();
            // Die Fassung ist schon bestimmt (samt Hash, wo es keine ChangeTime gibt) und die
            // Lease gehalten: Die Quellenprobe liest die Bytes ueber denselben Griff. Die
            // Closure haelt die Haltung fuer die Dauer des Jobs, auch wenn der Aufrufer, der
            // sie gestartet hat, schon gegangen ist.
            let quelle = PcmQuelle::aus_haltung(&unter_der_lease, &mut abbrechen)?;
            let bytes = quelleninfo_bytes(&quelle);
            Ok::<_, crate::ressourcen::pcm_stream::Streamfehler>(Erzeugt::neu(quelle, bytes))
        });
        match warte_mit_abbruch(anfrage, &soll_abbrechen).await {
            Ok(leihe) => {
                if soll_abbrechen() {
                    return Err(Brokerfehler::Abgebrochen.into());
                }
                return Ok(((*leihe).clone(), Arc::clone(haltung.anker())));
            }
            Err(fehler)
                if kapazitaetsfehler(&fehler) && tokio::time::Instant::now() < kapazitaetsfrist =>
            {
                kapazitaetspause_mit_abbruch(&soll_abbrechen, kapazitaetsfrist).await?;
                if tokio::time::Instant::now() >= kapazitaetsfrist {
                    return Err(fehler.into());
                }
            }
            Err(fehler) => return Err(fehler.into()),
        }
    }
}

/// Ergebnis einer begrenzten Analyse — und wie viel sie gesehen hat.
///
/// Die Fensterlaenge kommt aus derselben Rechnung, die den Decode begrenzt. Sie
/// getrennt nachzurechnen waere eine zweite Wahrheit: Wer
/// `ANALYSE_FENSTER_SEKUNDEN` aendert, aendert sonst nur eine von beiden.
pub(super) struct Analyseergebnis {
    pub leihe: crate::ressourcen::RessourcenLeihe<Option<crate::analyze::Analyse>>,
    /// Sekunden ab Frame null, die Tempo, Beatgrid und Tonart gesehen haben. Hat die
    /// Analyse die ganze Datei gesehen, gibt es nichts zu melden.
    pub fenster_s: Option<u32>,
}

/// Analysiert einen fest begrenzten Quellanfang unter demselben globalen
/// Haushalt. Die volle Tracklaenge beeinflusst weder PCM-Residenz noch
/// Analyse-Arbeitsraum; der Zeitbezug beginnt weiterhin bei Frame null.
pub(super) async fn analyse_anfordern(
    state: &Arc<AppState>,
    deck: DeckId,
    generation: u64,
    quelle: PcmQuelle,
) -> Result<Analyseergebnis, Brokerfehler> {
    let zustand = Arc::clone(state);
    analyse_anfordern_mit_abbruch(
        state,
        quelle,
        Some(ladeabsicht(deck, generation, 2)),
        move || zustand.deck_generation(deck) != generation,
    )
    .await
}

/// Dieselbe begrenzte Analyse fuer jeden Verbraucher einer Quelle. Der
/// Ergebnisschluessel enthaelt nur Quellenidentitaet, Verfahrensrevision und
/// Fensterlaenge; Deck- oder Stapelzugehoerigkeit veraendern das Ergebnis
/// daher nicht und koennen denselben Cacheeintrag teilen.
pub(super) async fn analyse_anfordern_mit_abbruch<F>(
    state: &Arc<AppState>,
    quelle: PcmQuelle,
    absicht: Option<Absicht>,
    soll_abbrechen: F,
) -> Result<Analyseergebnis, Brokerfehler>
where
    F: Fn() -> bool + Clone + Send + 'static,
{
    let broker = state.ressourcen();
    if soll_abbrechen() {
        return Err(Brokerfehler::Abgebrochen);
    }
    let frames = quelle.info().frames.unwrap_or(0);
    let analyse_frames = frames
        .min(u64::from(quelle.info().abtastrate).saturating_mul(ANALYSE_FENSTER_SEKUNDEN))
        .min(ANALYSE_FENSTER_FRAMES_MAX);
    // Was die Analyse gesehen hat, in ganzen Sekunden. Ohne bekannte Quellenlaenge
    // (`frames == 0`) ist die Frage nicht beantwortbar; dann steht hier nichts statt
    // einer geratenen Zahl.
    let abtastrate = quelle.info().abtastrate;
    let fenster_s = (frames > 0 && analyse_frames < frames && abtastrate > 0)
        .then(|| (analyse_frames as f64 / f64::from(abtastrate)).round() as u32);
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: ANALYSE_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: ANALYSE_ERGEBNIS_MAX_BYTES,
        ergebnis: Some(Ressourcenschluessel {
            quelle: quelle.schluessel().clone(),
            art: Ressourcenart::Analyse,
            verfahrens_revision: ANALYSE_REVISION,
            parameter_digest: analyse_frames,
        }),
        absicht,
    };
    let pfad = quelle.pfad().to_path_buf();
    let fassung = quelle.fassung().clone();
    // Die Analyse liest ueber genau den gehaltenen Griff — unter einer Lease: Ein
    // Deck traegt seine eigene (die Kopie der Quelle haengt an ihm), ein Stapel nimmt
    // fuer die Dauer der Analyse eine. Die Lease muss dieselbe Generation halten, aus
    // der der Schluessel dieser Quelle stammt; sonst wird nichts unter diesem
    // Schluessel abgelegt.
    let lease = if quelle.anker().is_some() {
        None
    } else {
        let haltung = broker.quelle_halten(&pfad, Jobklasse::Analyse).await?;
        if !haltung.fassung().dieselbe_generation(&fassung) {
            return Err(arbeitsfehler(
                crate::ressourcen::pcm_stream::Streamfehler::QuelleGeaendert,
            ));
        }
        Some(haltung)
    };
    // Der Worker haelt die Datei selbst: Geht der Aufrufer vor ihm — ein neuer Ladeauftrag, das
    // Entladen des Decks, eine Stapelabsicht, die verfaellt —, faellt seine Lease (beim Deck: die
    // Kopie der Quelle samt Anker), waehrend der Worker noch liest. Beides, der Anker des Decks und
    // die Lease des Stapels, zieht deshalb in die Closure und faellt mit ihr.
    let leseanker = quelle
        .anker()
        .cloned()
        .or_else(|| lease.as_ref().map(|haltung| Arc::clone(haltung.anker())))
        .ok_or_else(|| arbeitsfehler("Analysequelle hat keinen gehaltenen Dateigriff"))?;
    let halter = (Arc::clone(&leseanker), lease.clone());
    let anfrage = broker.anfordern_haltend(halter, bedarf, move |schein| {
        let mut abbrechen = || schein.soll_abbrechen();
        let zugriff =
            crate::ressourcen::wellenfenster::Wellenquelle::aus_anker(&fassung, &leseanker);
        let puffer = analyse_fenster(zugriff, analyse_frames, &mut abbrechen)?;
        if schein.soll_abbrechen() {
            return Err(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen);
        }
        let analyse = crate::analyze::analysiere_mit_abbruch(&puffer, &mut abbrechen)
            .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen)?;
        if schein.soll_abbrechen() {
            return Err(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen);
        }
        let danach = leseanker
            .fassung()
            .map_err(|_| crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert)?;
        if schein.soll_abbrechen() {
            return Err(crate::ressourcen::wellenfenster::Fensterfehler::Abgebrochen);
        }
        if danach != fassung {
            return Err(crate::ressourcen::wellenfenster::Fensterfehler::QuelleGeaendert);
        }
        Ok(Erzeugt::neu(
            analyse,
            size_of::<Option<crate::analyze::Analyse>>() as u64,
        ))
    });
    let ergebnis = warte_mit_abbruch(anfrage, &soll_abbrechen).await;
    if soll_abbrechen() {
        return Err(Brokerfehler::Abgebrochen);
    }
    ergebnis.map(|leihe| Analyseergebnis { leihe, fenster_s })
}

pub(super) async fn analyse_mit_kapazitaetsretry(
    state: &Arc<AppState>,
    deck: DeckId,
    generation: u64,
    quelle: PcmQuelle,
) -> Result<Analyseergebnis, Brokerfehler> {
    for versuch in 0..1_200 {
        if state.deck_generation(deck) != generation {
            return Err(Brokerfehler::Ueberholt);
        }
        match analyse_anfordern(state, deck, generation, quelle.clone()).await {
            Ok(analyse) => return Ok(analyse),
            Err(
                fehler @ Brokerfehler::Abgewiesen(
                    Ablehnung::WarteschlangeVoll
                    | Ablehnung::KlassenwarteschlangeVoll
                    | Ablehnung::VerbraucherlisteVoll,
                ),
            ) if versuch < 1_199 => {
                let _ = fehler;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(fehler) => return Err(fehler),
        }
    }
    unreachable!("die begrenzte Retrieschleife gibt im letzten Durchlauf zurueck")
}

/// Erzeugt die Deckuebersicht in begrenzten Teilfenstern. Fuer lange Quellen
/// darf der Aufrufer dies nach dem hoerbaren Laden im Hintergrund starten;
/// die Ausgabe bleibt unabhaengig von der Trackdauer auf 100.000 Spalten
/// begrenzt.
pub(super) struct Deckwellenform {
    pub welle: GerechneteWellenform,
    pub quellenfassung: String,
}

pub(super) async fn wellenform_anfordern(
    state: &Arc<AppState>,
    deck: DeckId,
    generation: u64,
    quelle: &PcmQuelle,
) -> Result<Deckwellenform, Brokerfehler> {
    let info = quelle.info();
    let frames = info.frames.unwrap_or(0);
    let dauer_s = frames as f64 / f64::from(info.abtastrate);
    let spalten = frames
        .div_ceil(128)
        .clamp(1, u64::from(DECK_WELLENSPALTEN_MAX)) as u32;
    let zustand = Arc::clone(state);
    let hwp = super::wellen::pyramidenfenster_gehalten_mit_abbruch(
        state.ressourcen(),
        quelle,
        Pyramidenanfrage {
            von_s: 0.0,
            bis_s: dauer_s,
            spalten,
            mit_farbe: true,
            mit_onsets: false,
        },
        Some(wellen_absicht(deck, generation)),
        move || zustand.deck_generation(deck) != generation,
    )
    .await?;
    Ok(Deckwellenform {
        welle: hwp_gesamt_in_hwf(&hwp, frames).map_err(arbeitsfehler)?,
        quellenfassung: hwp.quellenfassung().to_string(),
    })
}

/// Ein neuer HTTP-Versuch rechnet auf derselben gehaltenen Streamquelle erneut.
pub(super) fn wiederhole_wellenform(state: Arc<AppState>, deck: DeckId, generation: u64) {
    let Some(griff) = state
        .deck_stream(deck)
        .filter(|g| g.generation == generation)
    else {
        return;
    };
    let quelle = griff.stand().quelle.clone();
    if !super::grafikfehler::deckfehler_entfernen(deck, generation) {
        return;
    }
    starte_wellenform(state, deck, generation, griff, quelle);
}

/// Eine lange Uebersichtswelle darf den ersten Ton nicht aufhalten. Nach dem
/// erfolgreichen Ring-Push rechnet sie unter der niedrigeren Wellenklasse
/// weiter und publiziert nur, solange genau diese Streamquelle noch im Deck liegt.
pub(super) fn starte_wellenform(
    state: Arc<AppState>,
    deck: DeckId,
    generation: u64,
    griff: DeckStreamGriff,
    quelle: PcmQuelle,
) {
    // Die Hintergrundrechnung haelt denselben Dateigriff wie der PCM-Strom.
    // Ein spaeterer Austausch des Namens darf die Deckwelle nicht umfaerben.
    tokio::spawn(async move {
        let beginn = std::time::Instant::now();
        let mut versuch = 0;
        let gerechnet = loop {
            versuch += 1;
            if state.deck_generation(deck) != generation || !state.ist_deck_stream(deck, &griff) {
                return;
            }
            match wellenform_anfordern(&state, deck, generation, &quelle).await {
                Ok(welle) => break welle,
                Err(Brokerfehler::Abgewiesen(
                    Ablehnung::WarteschlangeVoll
                    | Ablehnung::KlassenwarteschlangeVoll
                    | Ablehnung::VerbraucherlisteVoll,
                )) if versuch < 3 => tokio::time::sleep(Duration::from_millis(700)).await,
                Err(Brokerfehler::Abgebrochen | Brokerfehler::Ueberholt)
                | Err(Brokerfehler::Abgewiesen(Ablehnung::UeberholteAbsicht)) => return,
                Err(fehler) => {
                    super::grafikfehler::merke_deckfehler(deck, generation, &fehler);
                    warn!(deck = ?deck, generation, %fehler, "Deck-Wellenform nicht erzeugt");
                    return;
                }
            }
        };

        let _audio_spiegel_folge = state.audio_spiegel_sperre();
        if state.deck_generation(deck) != generation || !state.ist_deck_stream(deck, &griff) {
            return;
        }
        let Deckwellenform {
            welle: gerechnet,
            quellenfassung,
        } = gerechnet;
        let Some(mut info) = state
            .track_info(deck)
            .filter(|i| i.generation == generation)
        else {
            return;
        };
        info.wellenform_stride = gerechnet.stride;
        info.wellenform_buckets = gerechnet.buckets;
        info.wellenform_ms = beginn.elapsed().as_millis() as u64;
        info.speicher_mib += gerechnet.bytes.capacity() as f32 / MIB as f32;
        let Some(url) =
            state.setze_wellenform_gehalten(deck, generation, gerechnet.bytes, quellenfassung)
        else {
            return;
        };
        info.wellenform_url = url;
        state.setze_track_info(deck, Some(info));
    });
}

pub(super) fn wellen_absicht(deck: DeckId, generation: u64) -> Absicht {
    ladeabsicht(deck, generation, 3)
}

fn ladeabsicht(deck: DeckId, generation: u64, stufe: u64) -> Absicht {
    Absicht {
        bereich: format!("deck:{}:laden", deck.kurz()),
        generation: generation.saturating_mul(8).saturating_add(stufe).max(1),
    }
}

fn quelleninfo_bytes(quelle: &PcmQuelle) -> u64 {
    size_of::<PcmQuelle>() as u64
        + quelle.pfad().as_os_str().to_string_lossy().len() as u64
        + quelle.schluessel().algorithmus.len() as u64
        + quelle.schluessel().fingerprint.len() as u64
        // Der Dekodierhinweis der Quelle ist ein kurzer Satz, aber er liegt im
        // Cache. Was der Broker verbucht, muss auch ihn enthalten.
        + quelle
            .nachweis()
            .hinweis
            .as_ref()
            .map_or(0, |satz| satz.len() as u64)
}

fn arbeitsfehler(fehler: impl std::fmt::Display) -> Brokerfehler {
    Brokerfehler::Arbeit(Arc::from(fehler.to_string()))
}

/// Der Rückfalltakt der Pumpe. Die Weckung bei einer neuen Absicht geschieht
/// gezielt über [`DeckStream::wecken`] — dieser Takt folgt nur dem laufenden Kopf.
const PUMPE_TAKT: Duration = Duration::from_millis(25);
/// Wie lange eine Transportabsicht den Cursor der Pumpe führt, auch wenn die
/// Telemetrie sie nie bestätigt — der Befehl kann verworfen worden sein, und
/// eine Absicht, die ewig führt, plante ein Ziel, an dem das Deck nie steht.
const ABSICHT_FRIST: Duration = Duration::from_millis(150);
/// Ab dieser Nähe zum Ziel gilt eine Absicht als vom Deck ausgeführt: Die
/// Telemetrie führt den Cursor wieder.
const ABSICHT_NAEHE_FRAMES: u64 = 2_048;
/// So lange muss ein Deck am Ende stehen, bevor die Pumpe seinen Anfang für den
/// Neustart vorbereitet. Wer nach dem Ende gleich an eine andere Stelle springt,
/// hat dann noch nichts verschwendet.
const RUHE_NACH_ENDE: Duration = Duration::from_millis(200);
/// Die erste Wiederholpause nach einem fehlgeschlagenen Blockwunsch; sie
/// verdoppelt sich bis [`WIEDERHOLPAUSE_MAX`].
const WIEDERHOLPAUSE_ERSTE: Duration = Duration::from_millis(50);
const WIEDERHOLPAUSE_MAX: Duration = Duration::from_millis(250);
/// Nach so vielen Fehlschlägen in Folge gibt die Pumpe einen Block auf, bis eine
/// neue Absicht kommt — rund 2,6 s, kürzer als die Frist des Decks (3 s). Eine
/// Quelle, die nie kommt, wird nicht im Takt von 25 ms angefragt.
const AUFGABE_NACH: u8 = 12;
/// Hat der Broker für einen kritischen Block keinen Platz ([`block_voll`]:
/// Warteschlange oder Cache voll), fragt die Pumpe in dieser Pause erneut,
/// höchstens [`KRITISCH_VOLL_WIEDERHOLUNGEN`]-mal (zusammen 100 ms) — danach gilt
/// der Takt.
const KRITISCH_VOLL_PAUSE: Duration = Duration::from_millis(4);
const KRITISCH_VOLL_WIEDERHOLUNGEN: u8 = 25;
/// Solange der veroeffentlichte Vorrat am Kopf unter dieser Zahl liegt
/// (zwei Bloecke, rund 1,4 s), geht jeder neue Block sofort in ein Fenster;
/// darueber wartet der Rest einer Runde bis zu ihrem Ende. Ein Deck im Fluss
/// hat mehr als vier Bloecke Vorrat und sieht nur ein Fenster je Runde.
const VORRAT_VERSANDBEREIT_FRAMES: u64 = 2 * PCM_BLOCK_FRAMES as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Transport {
    /// Seek, Hotcue: ein absolutes Ziel in Frames der Datei.
    Ziel(u64),
    /// Beat-Jump: ein Abstand von der jetzigen Stelle.
    Relativ(i64),
    /// Play: ab dem jetzigen Kopf, am Ende ab dem Anfang.
    Start,
    /// Stop: zurück an den Anfang.
    Stopp,
    /// Schleife gesetzt (von, bis in Frames) oder aus.
    Schleife(Option<(u64, u64)>),
    /// Schleife über Schläge (von, bis in Frames): Kommt ihr Anfang erst noch, läuft das Deck hinein, statt an ihn zu
    /// springen.
    Beatloop(u64, u64),
}

impl Transport {
    /// Von welcher Stelle die Pumpe bei diesem Befehl ausgeht: von der, von der auch das Deck ausgeht.
    ///
    /// Sprünge um Schläge und Beatloops zählt es ab der gehörten Stelle. Alles andere lässt den Lesekopf, wo er
    /// ist.
    pub(super) fn ausgangsstelle(self, telemetrie: &crate::audio::Telemetrie, deck: DeckId) -> u64 {
        let stand = &telemetrie.decks[deck.index()];
        match self {
            Self::Relativ(_) | Self::Beatloop(..) => stand.position.load(Ordering::Relaxed),
            Self::Ziel(_) | Self::Start | Self::Stopp | Self::Schleife(_) => stand.lesekopf(),
        }
    }
}

/// Der erwartete Kopf eines Decks nach einem Transportbefehl.
#[derive(Clone, Copy, Debug)]
struct Transportabsicht {
    cursor: u64,
    seit: Instant,
}

/// Ein Decklauf bleibt klein: Quelle, sechs PCM-Leihen und Planungszahlen.
pub(super) struct DeckStreamStand {
    generation: u64,
    quelle: PcmQuelle,
    frames: u64,
    vorhalt: StreamVorhalt,
    schleife: Option<Framebereich>,
    fehler_gemeldet: bool,
    /// Die jüngste Transportabsicht, solange die Telemetrie sie nicht bestätigt
    /// hat. Sie führt den Cursor der Pumpe.
    absicht: Option<Transportabsicht>,
    /// Seit wann das Deck am Ende steht (Telemetrie `amEnde`).
    am_ende_seit: Option<Instant>,
    veroeffentlicht: [Option<u64>; VORHALTE_SLOTS],
    /// Fehlschläge je Ringslot in Folge und wann der nächste Versuch frühestens
    /// kommt (Wiederholpause, Aufgabe).
    slot_fehler: [u8; VORHALTE_SLOTS],
    slot_ruhe: [Option<Instant>; VORHALTE_SLOTS],
    /// Der Satz zur jüngsten Aufgabe eines Blocks ([`AUFGABE_NACH`]) — Stelle und Grund. Gemeldet
    /// wird er nur, solange ein Slot noch aufgegeben ist ([`DeckStreamStand::aufgabe`]): Setzt eine
    /// neue Absicht oder ein neuer Plan die Fehlschläge zurück, verschwindet er von selbst.
    aufgabe_satz: Option<String>,
}

/// Ein Stream im Deck, wie der Steuerpfad ihn hält: der Stand hinter einem
/// kurzen Schloss, dazu das, was ohne Schloss lesbar sein muss.
pub(super) struct DeckStream {
    /// Die Ladegeneration dieser Quelle. Unveränderlich, also ohne Schloss
    /// lesbar — der Statusbericht braucht sie, ohne die Pumpe zu stören.
    pub(super) generation: u64,
    stand: Mutex<DeckStreamStand>,
    wecker: Notify,
    /// Die geteilten Wartezähler dieses Decks; jedes Fenster trägt denselben.
    zaehler: Arc<StreamZaehler>,
}

pub(super) type DeckStreamGriff = Arc<DeckStream>;

impl DeckStream {
    fn stand(&self) -> MutexGuard<'_, DeckStreamStand> {
        self.stand
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Weckt die Pumpe jetzt, statt auf ihren nächsten Takt zu warten.
    pub(super) fn wecken(&self) {
        self.wecker.notify_one();
    }

    /// Meldet einen Transportbefehl: Die Absicht führt ab jetzt den Cursor der
    /// Pumpe, und die Pumpe wird geweckt. `position` und `am_ende` sind der
    /// letzte Stand der Telemetrie.
    ///
    /// Eine Absicht, die den Cursor nicht verschiebt, weckt nicht (Play nach einem
    /// Seek, dasselbe Ziel noch einmal): Sie hat dem Plan nichts Neues zu sagen, und
    /// ein Weckruf bräche die Arbeit der laufenden Runde ab — den Block, den die Pumpe
    /// gerade holt, müsste sie danach von vorn anfordern.
    pub(super) fn transport(&self, transport: Transport, position: u64, am_ende: bool) {
        let jetzt = Instant::now();
        let aendert = {
            let mut stand = self.stand();
            let vorher = stand
                .absicht
                .filter(|a| jetzt.saturating_duration_since(a.seit) < ABSICHT_FRIST)
                .map(|a| a.cursor);
            stand.absicht_stellen(transport, position, am_ende, jetzt);
            let nachher = stand.absicht.map(|a| a.cursor);
            match (vorher, nachher) {
                (Some(alt), Some(neu))
                    if !matches!(transport, Transport::Schleife(_) | Transport::Beatloop(..)) =>
                {
                    alt.abs_diff(neu) > ABSICHT_NAEHE_FRAMES
                }
                _ => true,
            }
        };
        if aendert {
            self.wecken();
        }
    }

    /// PCM, das am Kopf ohne Lücke lesbar ist (siehe
    /// [`vorrat_frames`]) — aus dem zuletzt gebauten Fenster.
    pub(super) fn vorrat(&self, position: u64, schleife: Option<(u64, u64)>) -> u64 {
        let stand = self.stand();
        let schleife = schleife.and_then(|(von, bis)| Framebereich::neu(von, bis).ok());
        vorrat_frames(&stand.veroeffentlicht, position, stand.frames, schleife)
    }

    /// Der Satz für den Statusbericht, solange die Pumpe einen Block dieses Decks aufgegeben
    /// hat. Steuerpfad, kurzes Schloss — wie [`Self::vorrat`].
    pub(super) fn aufgabe(&self) -> Option<String> {
        self.stand().aufgabe()
    }
}

impl DeckStreamStand {
    /// Ein Block ist [`AUFGABE_NACH`]-mal in Folge gescheitert: Die Pumpe fragt ihn erst nach der
    /// nächsten Absicht wieder an. Ein spielendes Deck spielt dann seinen Vorrat aus, wartet die Frist
    /// und hält an — der Satz sagt der Oberfläche, wo und warum.
    fn block_aufgegeben(&mut self, von_frame: u64, grund: &dyn std::fmt::Display) {
        let rate = self.quelle.info().abtastrate.max(1);
        let sekunden = format!("{:.1}", von_frame as f64 / f64::from(rate)).replace('.', ",");
        self.aufgabe_satz = Some(format!(
            "Die Quelle ab {sekunden} s ist nicht lesbar ({grund}). \
             Die Engine versucht es erst beim nächsten Start, Sprung oder Laden wieder."
        ));
    }

    /// Der Satz der Aufgabe — nur, solange noch ein Slot aufgegeben ist.
    fn aufgabe(&self) -> Option<String> {
        self.slot_fehler
            .iter()
            .any(|&n| n >= AUFGABE_NACH)
            .then(|| self.aufgabe_satz.clone())
            .flatten()
    }

    /// Der Cursor, an dem die Pumpe jetzt plant.
    ///
    /// 1. Eine Transportabsicht führt, bis die Telemetrie dieselbe Stelle
    ///    zeigt (das Deck hat den Befehl ausgeführt) oder [`ABSICHT_FRIST`]
    ///    vergangen ist. So wartet der Vorhalt nicht auf die Callback-Periode,
    ///    die zwischen Befehl und Telemetrie liegt.
    fn cursor_bestimmen(&mut self, position: u64, am_ende: bool, jetzt: Instant) -> u64 {
        if let Some(a) = self.absicht {
            let ausgefuehrt = position.abs_diff(a.cursor) <= ABSICHT_NAEHE_FRAMES;
            let abgelaufen = jetzt.saturating_duration_since(a.seit) >= ABSICHT_FRIST;
            if ausgefuehrt || abgelaufen {
                self.absicht = None;
            } else {
                return a.cursor;
            }
        }
        if am_ende {
            let seit = *self.am_ende_seit.get_or_insert(jetzt);
            if jetzt.saturating_duration_since(seit) >= RUHE_NACH_ENDE {
                return 0;
            }
        } else {
            self.am_ende_seit = None;
        }
        position
    }

    /// Nimmt einen Transportbefehl als Absicht an. Eine noch führende Absicht
    /// ist die Basis für den nächsten relativen Sprung — zwei Beat-Jumps kurz
    /// hintereinander summieren sich, statt dass der zweite vom alten Kopf
    /// ausgeht.
    fn absicht_stellen(
        &mut self,
        transport: Transport,
        position: u64,
        am_ende: bool,
        jetzt: Instant,
    ) {
        let letzter = self.frames.saturating_sub(1);
        let fuehrend = self
            .absicht
            .filter(|a| jetzt.saturating_duration_since(a.seit) < ABSICHT_FRIST);
        // Am Ende steht der Kopf auf dem Anfang des nächsten Plays.
        let basis = fuehrend.map_or(if am_ende { 0 } else { position }, |a| a.cursor);
        let cursor = match transport {
            Transport::Ziel(frame) => frame,
            Transport::Relativ(abstand) => basis.saturating_add_signed(abstand),
            Transport::Start => basis,
            Transport::Stopp => 0,
            // Liegt der Kopf ausserhalb der neuen Schleife, springt das Deck an
            // ihren Anfang — dorthin muss der Vorhalt.
            Transport::Schleife(Some((von, bis))) if basis < von || basis >= bis => von,
            Transport::Schleife(_) => basis,
            // Ein Beatloop, dessen Anfang höchstens eine Länge voraus liegt, lässt den Kopf stehen, wo er ist.
            Transport::Beatloop(von, bis)
                if basis < bis && von.saturating_sub(basis) <= bis.saturating_sub(von) =>
            {
                basis
            }
            // Sonst geht das Deck um ganze Längen hinein ([`crate::deck::Deck::setze_beatloop`]).
            Transport::Beatloop(von, bis) => {
                let laenge = bis.saturating_sub(von).max(1) as i64;
                von + (basis as i64 - von as i64).rem_euclid(laenge) as u64
            }
        }
        .min(letzter);
        self.absicht = Some(Transportabsicht {
            cursor,
            seit: jetzt,
        });
        // Eine neue Absicht ist eine neue Gelegenheit.
        self.slot_fehler = [0; VORHALTE_SLOTS];
        self.slot_ruhe = [None; VORHALTE_SLOTS];
    }
}

/// Ergebnis der Erstvorbereitung. Der Griff bleibt im Steuerpfad, der Kasten
/// geht ueber den Befehlsring in den Callback.
pub(super) struct Vorbereitet {
    pub griff: DeckStreamGriff,
    pub quelle: Box<DeckStreamQuelle>,
    pub residente_pcm_bytes: u64,
}

/// Baut das erste vollstaendig lesbare Fenster. Es wird bewusst fertig
/// dekodiert, bevor `trackLoaded` bestaetigt wird: Ein angenommener Track darf
/// nicht mit einem planbaren Startunterlauf beginnen.
pub(super) async fn vorbereiten(
    state: &Arc<AppState>,
    deck: DeckId,
    generation: u64,
    quelle: PcmQuelle,
) -> Result<Vorbereitet, String> {
    let broker = state.ressourcen();
    let info = quelle.info();
    let frames = info.frames.ok_or_else(|| {
        "Die spielbare Quellenlaenge konnte nicht speicherbegrenzt bestimmt werden.".to_string()
    })?;
    if frames == 0 {
        return Err("Die Audiospur enthaelt keine spielbaren Frames.".to_string());
    }

    let mut vorhalt = StreamVorhalt::neu(deck.index() as u8, info).map_err(|e| e.to_string())?;
    let mut plan = vorhalt.steuerung_mut().cursor_fortschreiben(0);
    praegung(&mut plan, generation);
    vorhalt.plan_uebernehmen(&plan);

    for wunsch in plan.wuensche.iter().copied() {
        if state.deck_generation(deck) != generation {
            return Err("Ladevorgang durch eine neuere Absicht ersetzt".into());
        }
        match block_mit_kapazitaetsretry(broker, quelle.clone(), wunsch).await {
            Ok(block) => {
                if !vorhalt.block_uebernehmen(wunsch, block) {
                    return Err(
                        "Das Erstfenster wurde waehrend seiner Vorbereitung ersetzt.".into(),
                    );
                }
            }
            Err(fehler) => {
                vorhalt.block_fehlgeschlagen(wunsch);
                return Err(fehler.to_string());
            }
        }
    }

    let momentaufnahme = vorhalt.momentaufnahme();
    let residente_pcm_bytes = momentaufnahme.residente_bytes();
    let veroeffentlicht = momentaufnahme.belegung();
    // Die Zähler gehören dem Deck und überleben diese Quelle: Jedes Fenster
    // trägt denselben Verweis.
    let zaehler = state.stream_zaehler(deck);
    let quelle_fuer_callback = Box::new(
        DeckStreamQuelle::neu(generation, info.abtastrate, frames, momentaufnahme)
            .mit_zaehler(Arc::clone(&zaehler)),
    );
    Ok(Vorbereitet {
        griff: Arc::new(DeckStream {
            generation,
            stand: Mutex::new(DeckStreamStand {
                generation,
                quelle,
                frames,
                vorhalt,
                schleife: None,
                fehler_gemeldet: false,
                absicht: None,
                am_ende_seit: None,
                veroeffentlicht,
                slot_fehler: [0; VORHALTE_SLOTS],
                slot_ruhe: [None; VORHALTE_SLOTS],
                aufgabe_satz: None,
            }),
            wecker: Notify::new(),
            zaehler,
        }),
        quelle: quelle_fuer_callback,
        residente_pcm_bytes,
    })
}

/// Liefert eine Wiederaufbaumomentaufnahme fuer einen neuen Audiostream — und
/// ist zugleich das Fenster, das die Pumpe veroeffentlicht. Sie merkt sich,
/// welche Bloecke es traegt: Daraus rechnet der Statusbericht den Vorrat.
pub(super) fn momentaufnahme(griff: &DeckStreamGriff) -> Box<DeckStreamQuelle> {
    let mut stand = griff.stand();
    let fenster = stand.vorhalt.momentaufnahme();
    stand.veroeffentlicht = fenster.belegung();
    Box::new(
        DeckStreamQuelle::neu(
            stand.generation,
            stand.quelle.info().abtastrate,
            stand.frames,
            fenster,
        )
        .mit_zaehler(Arc::clone(&griff.zaehler)),
    )
}

/// Die Telemetrie eines Decks, soweit die Pumpe sie braucht.
#[derive(Clone, Copy)]
struct Kopf {
    position: u64,
    am_ende: bool,
    schleife: Option<Framebereich>,
}

/// Liest Kopf und Schleife aus der Telemetrie des Callbacks (nur Atomics).
fn lies_kopf(state: &AppState, deck: DeckId) -> Option<Kopf> {
    let audio = state.audio();
    let audio = audio.as_ref()?;
    Some(kopf_aus(audio.telemetrie(), deck))
}

/// Der Kopf eines Decks, wie ihn der Callback meldet.
///
/// Vor einer Schleife plant die Pumpe geradeaus. In einen Beatloop, dessen Anfang noch kommt, läuft das Deck hinein.
fn kopf_aus(telemetrie: &crate::audio::Telemetrie, deck: DeckId) -> Kopf {
    let deckstand = &telemetrie.decks[deck.index()];
    // Der Lesekopf, nicht die gehörte Stelle: Gebraucht wird der Block, den der Leser gleich anfasst.
    let position = deckstand.lesekopf();
    Kopf {
        position,
        am_ende: deckstand.am_ende.load(Ordering::Relaxed),
        schleife: deckstand
            .loop_an
            .load(Ordering::Relaxed)
            .then(|| {
                let von = deckstand.loop_von.load(Ordering::Relaxed);
                (position >= von)
                    .then(|| {
                        Framebereich::neu(von, deckstand.loop_bis.load(Ordering::Relaxed)).ok()
                    })
                    .flatten()
            })
            .flatten(),
    }
}

/// Eine Runde der Pumpe: was jetzt zu holen ist, in der Reihenfolge, in der es
/// gebraucht wird.
struct Runde {
    quelle: PcmQuelle,
    wuensche: Vec<Blockwunsch>,
    /// Die Blöcke, die am Kopf für „bereit" da sein müssen.
    kritisch: Vec<u64>,
    /// Ein kritischer Block ruht (Wiederholpause oder aufgegeben): Dann ist
    /// alles Übrige nutzlos und bleibt liegen.
    blockiert: bool,
    plan_geaendert: bool,
}

enum Ausgang {
    Fertig,
    NeueAbsicht,
    Verloren,
}

/// Die Wiederholpause nach dem n-ten Fehlschlag in Folge: 50 ms, 100 ms, 200 ms,
/// danach 250 ms.
fn wiederholpause(fehlschlaege: u8) -> Duration {
    let verdopplungen = u32::from(fehlschlaege.saturating_sub(1)).min(8);
    (WIEDERHOLPAUSE_ERSTE * 2u32.pow(verdopplungen)).min(WIEDERHOLPAUSE_MAX)
}

/// Welcher Transportbefehl steckt in diesem Audiobefehl? Die Pumpe erfährt ihn vor
/// dem Callback: Der Handler meldet ihn über [`AppState::deck_transport`], bevor er
/// ihn in den Ring stellt.
pub(super) fn transport_aus_befehl(befehl: &AudioBefehl) -> Option<(DeckId, Transport)> {
    Some(match befehl {
        AudioBefehl::DeckPlay(deck) => (*deck, Transport::Start),
        AudioBefehl::DeckStop(deck) => (*deck, Transport::Stopp),
        // Der Rücksprung des Cue-Knopfs hält an einem Ziel: Der Vorhalt holt den Block dort.
        AudioBefehl::DeckStopBei(deck, frame) => (*deck, Transport::Ziel(*frame)),
        AudioBefehl::DeckSuche(deck, frame) => (*deck, Transport::Ziel(*frame)),
        AudioBefehl::DeckSpringeRelativ(deck, abstand) => (*deck, Transport::Relativ(*abstand)),
        AudioBefehl::DeckLoop(deck, von, bis) => (*deck, Transport::Schleife(Some((*von, *bis)))),
        AudioBefehl::DeckBeatloop(deck, von, bis) => (*deck, Transport::Beatloop(*von, *bis)),
        AudioBefehl::DeckLoopAus(deck) => (*deck, Transport::Schleife(None)),
        _ => return None,
    })
}

/// Startet genau eine Vorhaltepumpe fuer diesen Griff. `AppState` entscheidet
/// ueber `Arc::ptr_eq`, ob der Lauf noch der aktuelle des Decks ist.
///
/// Die Pumpe holt in der Reihenfolge, in der gehoert wird: zuerst die Bloecke,
/// die am Kopf fuer „bereit" da sein muessen, und sie veroeffentlicht das Fenster,
/// sobald diese da sind — nicht erst, wenn alle sechs des Vorhalts stehen.
pub(super) fn starte_pumpe(state: Arc<AppState>, deck: DeckId, griff: DeckStreamGriff) {
    tokio::spawn(async move {
        let generation = griff.generation;
        let broker = state.ressourcen().clone();
        let mut takt = tokio::time::interval(PUMPE_TAKT);
        takt.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut veroeffentlichung_offen = false;

        loop {
            tokio::select! {
                _ = takt.tick() => {}
                _ = griff.wecker.notified() => {}
            }
            // Eine Runde — und bei Vorrang einer neuen Absicht gleich die
            // naechste, ohne den Takt abzuwarten.
            loop {
                if !state.ist_deck_stream(deck, &griff) {
                    debug!(deck = ?deck, generation, "Deck-Vorhaltepumpe beendet");
                    return;
                }
                versuche_veroeffentlichen(&state, deck, &griff, &mut veroeffentlichung_offen);
                let Some(kopf) = lies_kopf(&state, deck) else {
                    break;
                };
                let runde = plane(&griff, kopf, Instant::now());
                if runde.plan_geaendert && runde.wuensche.is_empty() && !runde.blockiert {
                    // Nichts zu holen, aber der Plan hat Bloecke abgegeben: Das
                    // Fenster darf sie loslassen.
                    veroeffentlichung_offen = true;
                }
                match hole_wuensche(
                    &state,
                    deck,
                    &griff,
                    &broker,
                    runde,
                    &mut veroeffentlichung_offen,
                )
                .await
                {
                    Ausgang::Verloren => return,
                    Ausgang::NeueAbsicht => continue,
                    Ausgang::Fertig => {}
                }
                versuche_veroeffentlichen(&state, deck, &griff, &mut veroeffentlichung_offen);
                break;
            }
        }
    });
}

/// Das Ergebnis einer Blockanfrage an den Haushalt.
type BlockErgebnis = Result<
    crate::ressourcen::RessourcenLeihe<crate::ressourcen::pcm_stream::PcmBlock>,
    Brokerfehler,
>;

/// Wie die Pumpe den Folgeblock eines Starts anmeldet, dessen Kopf allein „bereit“ macht.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum VorabModus {
    /// Nie vorab: Der Folgeblock wird erst angemeldet, wenn der Kopf fertig ist.
    Aus,
    /// Bei vielen zugleich kalten Decks nimmt jeder Folgeblock einem fremden Kopf den Platz im Haushalt.
    Immer,
    /// Vorab nur in freie Kapazität und erst nach einer Gnadenfrist ([`VORAB_GNADE`]) — die Vorgabe.
    Frei,
}

/// Wie lange ein Vorab wartet, bevor es nach freier Kapazität fragt. In dieser Zeit melden die Pumpen, die im
/// selben Stoß starten, ihren Kopf an — und der geht vor jedem Folgeblock: Ohne die Frist verbrauchte das
/// erste Deck die freien Plätze mit seinem Folgeblock, bevor das letzte seinen Kopf angemeldet hat.
const VORAB_GNADE: Duration = Duration::from_millis(10);

/// Im Test-Build: der gestellte [`VorabModus`] (0 aus, 1 immer, 2 frei; jeder andere Wert heißt „nicht gestellt“,
/// dann gilt [`vorgabe_im_testbau`]). Die Diagnose stellt ihn; im Betrieb liest [`vorab_modus`] die Umgebung.
#[cfg(test)]
static VORAB_MODUS_TEST: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(u8::MAX);

/// Stellt den Modus im Test-Build.
#[cfg(test)]
pub(crate) fn setze_vorab_modus(modus: VorabModus) {
    let wert = match modus {
        VorabModus::Aus => 0,
        VorabModus::Immer => 1,
        VorabModus::Frei => 2,
    };
    VORAB_MODUS_TEST.store(wert, Ordering::Relaxed);
}

/// Nimmt den gestellten Modus zurück: Es gilt wieder die Vorgabe des Testbaus.
#[cfg(test)]
pub(crate) fn vorab_modus_zuruecksetzen() {
    VORAB_MODUS_TEST.store(u8::MAX, Ordering::Relaxed);
}

/// Die Vorgabe des Testbaus: die des Betriebs ([`VorabModus::Frei`]). Die Proben, die den Betrieb prüfen,
/// stellen den Modus nicht und sehen darum genau diese Vorgabe.
#[cfg(test)]
fn vorgabe_im_testbau() -> VorabModus {
    use crate::ressourcen::mutanten::aktiv;
    if aktiv("vorab_aus") {
        VorabModus::Aus
    } else if aktiv("vorab_immer") {
        VorabModus::Immer
    } else {
        VorabModus::Frei
    }
}

/// Der Modus, nach dem die Pumpe vorab anmeldet. Er wirkt nur in einer stummen Engine.
fn vorab_modus() -> VorabModus {
    #[cfg(test)]
    {
        match VORAB_MODUS_TEST.load(Ordering::Relaxed) {
            0 => VorabModus::Aus,
            1 => VorabModus::Immer,
            2 => VorabModus::Frei,
            _ => vorgabe_im_testbau(),
        }
    }
    #[cfg(not(test))]
    {
        static WERT: std::sync::OnceLock<VorabModus> = std::sync::OnceLock::new();
        *WERT.get_or_init(|| {
            match crate::ressourcen::pruefschalter::wert("HADES_PRUEF_VORAB")
                .as_deref()
                .map(str::trim)
            {
                Some("aus") => VorabModus::Aus,
                Some("immer") => VorabModus::Immer,
                _ => VorabModus::Frei,
            }
        })
    }
}

/// Eine Blockanfrage, die schon beim Haushalt liegt, bevor die Pumpe auf sie wartet: der Folgeblock
/// eines Starts, dessen Kopf allein „bereit“ macht.
///
/// Sie läuft in einem eigenen Task, damit die Anmeldung jetzt geschieht und nicht erst, wenn der Block
/// davor fertig ist.
///
/// Fällt sie, ohne abgeholt zu sein (neue Absicht, Fehler des Kopfblocks, Ende der Pumpe), bricht der `Drop`
/// den Task ab: Die Future fällt, die Anfragewache des Brokers meldet den Verbraucher ab — wie bei jeder
/// anderen Anfrage der Pumpe, die eine neue Absicht überholt.
struct Vorab {
    /// `None` als Ergebnis des Tasks heißt: nie angemeldet (keine freie Kapazität).
    handle: Option<tokio::task::JoinHandle<Option<BlockErgebnis>>>,
    /// Ob der Task seine Anfrage schon beim Haushalt hat. Solange er noch in der Gnadenfrist steht, wenn der
    /// Kopf fertig ist, holt die Pumpe den Folgeblock selbst und lässt ihn fallen.
    angemeldet: Arc<std::sync::atomic::AtomicBool>,
    /// Nur im Test-Build: wessen Folgeblock es ist und welcher — die Spur des Haushalts nennt „vorab
    /// geplant“, „verzichtet“, „abgeholt“ und „verworfen“ damit mit Deck und Block.
    #[cfg(test)]
    deck: u8,
    #[cfg(test)]
    block: u64,
}

impl Vorab {
    fn starte(
        broker: &Laufzeitbroker,
        quelle: PcmQuelle,
        wunsch: Blockwunsch,
        modus: VorabModus,
    ) -> Self {
        let broker = broker.clone();
        let angemeldet = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let im_task = Arc::clone(&angemeldet);
        #[cfg(test)]
        crate::ressourcen::trace::ereignis(|| {
            format!(
                "vorab geplant deck {} Block {}",
                wunsch.deck,
                wunsch.von_frame / u64::from(PCM_BLOCK_FRAMES)
            )
        });
        Self {
            handle: Some(tokio::spawn(async move {
                if modus != VorabModus::Immer {
                    tokio::time::sleep(VORAB_GNADE).await;
                    if !block_hat_sofort_platz(&broker, &quelle, wunsch) {
                        #[cfg(test)]
                        crate::ressourcen::trace::ereignis(|| {
                            format!(
                                "vorab verzichtet deck {} Block {}: keine freie Kapazität",
                                wunsch.deck,
                                wunsch.von_frame / u64::from(PCM_BLOCK_FRAMES)
                            )
                        });
                        return None;
                    }
                }
                im_task.store(true, Ordering::Relaxed);
                Some(block_anfordern(&broker, quelle, wunsch).await)
            })),
            angemeldet,
            #[cfg(test)]
            deck: wunsch.deck,
            #[cfg(test)]
            block: wunsch.von_frame / u64::from(PCM_BLOCK_FRAMES),
        }
    }

    /// Ob der Task seine Anfrage schon beim Haushalt hat (oder sie fertig ist).
    fn hat_angemeldet(&self) -> bool {
        self.angemeldet.load(Ordering::Relaxed)
            || self
                .handle
                .as_ref()
                .is_some_and(tokio::task::JoinHandle::is_finished)
    }

    /// Wird das Warten abgebrochen, bleibt die Anfrage in `self` und fällt mit ihm (und wird dabei
    /// abgebrochen).
    async fn abwarten(&mut self) -> Option<BlockErgebnis> {
        let Some(handle) = self.handle.as_mut() else {
            return Some(Err(Brokerfehler::Abgebrochen));
        };
        let ergebnis = match handle.await {
            Ok(ergebnis) => ergebnis,
            Err(_) => Some(Err(Brokerfehler::Abgebrochen)),
        };
        self.handle = None;
        #[cfg(test)]
        crate::ressourcen::trace::ereignis(|| {
            format!(
                "vorab abgeholt deck {} Block {}: {}",
                self.deck,
                self.block,
                match &ergebnis {
                    Some(Ok(_)) => "ok".to_string(),
                    Some(Err(fehler)) => format!("{fehler:?}"),
                    None => "nie angemeldet".to_string(),
                }
            )
        });
        ergebnis
    }
}

impl Drop for Vorab {
    fn drop(&mut self) {
        if let Some(handle) = self.handle.take() {
            #[cfg(test)]
            crate::ressourcen::trace::ereignis(|| {
                format!(
                    "vorab verworfen deck {} Block {}: {}",
                    self.deck,
                    self.block,
                    if handle.is_finished() {
                        "schon fertig"
                    } else if self.angemeldet.load(Ordering::Relaxed) {
                        "lief noch, angemeldet"
                    } else {
                        "lief noch, nie angemeldet"
                    }
                )
            });
            handle.abort();
        }
    }
}

/// Holt die Wuensche einer Runde nacheinander — bis auf die Bloecke am Kopf: Sind zwei davon kritisch
/// (ein Start kurz vor einer Blockgrenze braucht den Kopf und seinen Nachbarn), werden sie gleichzeitig
/// angefordert. Zwischen zwei Wuenschen — und waehrend jedes einzelnen — gilt eine neue Absicht (`Notify`)
/// mehr als der laufende Block. Das Fenster geht hinaus, sobald die Bloecke am Kopf stehen, und noch
/// einmal, wenn die Runde fertig ist: hoechstens zwei Fenster je Runde, weil jedes den Muellring des
/// Callbacks um einen Kasten fuellt.
async fn hole_wuensche(
    state: &Arc<AppState>,
    deck: DeckId,
    griff: &DeckStreamGriff,
    broker: &Laufzeitbroker,
    runde: Runde,
    veroeffentlichung_offen: &mut bool,
) -> Ausgang {
    let Runde {
        quelle,
        wuensche,
        kritisch,
        ..
    } = runde;
    let mut kritisch_gemeldet = false;
    // Das Ergebnis des zweiten Blocks eines gleichzeitig geholten Paars, bis die
    // Reihe an ihm ist (die Auswertung bleibt Block fuer Block, in Hoerreihenfolge).
    let mut zweites = None;
    let paarweise = wuensche.len() >= 2
        && kritisch.contains(&wuensche[0].von_frame)
        && kritisch.contains(&wuensche[1].von_frame);
    // Der Folgeblock eines Starts, dessen Nachbar nicht kritisch ist: vorab anmelden (in freie Kapazität, siehe
    // [`Vorab`]), später abholen.
    let modus = vorab_modus();
    let mut vorab = (modus != VorabModus::Aus
        && !paarweise
        && wuensche.len() >= 2
        && kritisch.contains(&wuensche[0].von_frame))
    .then(|| Vorab::starte(broker, quelle.clone(), wuensche[1], modus));
    for (i, wunsch) in wuensche.iter().copied().enumerate() {
        if !state.ist_deck_stream(deck, griff) {
            return Ausgang::Verloren;
        }
        // Der Kopf ist fertig: Hat der Task seine Anfrage schon beim Haushalt, wird sie abgeholt. Eine neue
        // Absicht gilt mehr als er; sein `Drop` bricht die Anfrage dann ab.
        let mut vorab_ergebnis: Option<Option<BlockErgebnis>> = None;
        if i == 1 && zweites.is_none() && vorab.is_some() {
            let mut angemeldet = vorab.take().expect("eben geprüft");
            if angemeldet.hat_angemeldet() {
                let abgeholt = tokio::select! {
                    biased;
                    _ = griff.wecker.notified() => None,
                    abgeholt = angemeldet.abwarten() => Some(abgeholt),
                };
                vorab_ergebnis = match abgeholt {
                    None => Some(None),
                    Some(Some(ergebnis)) => Some(Some(ergebnis)),
                    // Nie angemeldet (keine freie Kapazität): wie jeder andere Block.
                    Some(None) => None,
                };
            }
        }
        let ergebnis = if i == 1 && zweites.is_some() {
            zweites.take()
        } else if let Some(entschieden) = vorab_ergebnis {
            entschieden
        } else if i == 0 && paarweise {
            let zweiter = wuensche[1];
            tokio::select! {
                biased;
                _ = griff.wecker.notified() => None,
                (erstes, zweit) = async {
                    tokio::join!(
                        block_anfordern(broker, quelle.clone(), wunsch),
                        block_anfordern(broker, quelle.clone(), zweiter),
                    )
                } => {
                    zweites = Some(zweit);
                    Some(erstes)
                }
            }
        } else {
            let kritischer_wunsch = kritisch.contains(&wunsch.von_frame);
            let mut voll_versuche = 0u8;
            loop {
                let ergebnis = tokio::select! {
                    biased;
                    _ = griff.wecker.notified() => break None,
                    ergebnis = block_anfordern(broker, quelle.clone(), wunsch) => ergebnis,
                };
                if kritischer_wunsch
                    && matches!(&ergebnis, Err(fehler) if block_voll(fehler))
                    && voll_versuche < KRITISCH_VOLL_WIEDERHOLUNGEN
                {
                    voll_versuche += 1;
                    tokio::time::sleep(KRITISCH_VOLL_PAUSE).await;
                    continue;
                }
                break Some(ergebnis);
            }
        };
        let Some(ergebnis) = ergebnis else {
            let mut stand = griff.stand();
            for offen in &wuensche[i..] {
                stand.vorhalt.block_fehlgeschlagen(*offen);
            }
            return Ausgang::NeueAbsicht;
        };
        match ergebnis {
            Ok(block) => {
                // Der Kopf vor dem Schloss: `lies_kopf` nimmt den Audio-Griff.
                let kopf = lies_kopf(state, deck);
                let mut stand = griff.stand();
                let neu = stand.vorhalt.block_uebernehmen(wunsch, block);
                stand.fehler_gemeldet = false;
                let slot = usize::from(wunsch.slot);
                stand.slot_fehler[slot] = 0;
                stand.slot_ruhe[slot] = None;
                let kritisch_jetzt = neu && !kritisch_gemeldet && stand.vorhalt.kritisch_bereit();
                // Das Deck darf nicht am Ende seines Fensters stehen, waehrend der Rest des
                // Vorhalts noch dekodiert. Ein Start in den letzten Frames eines Blocks hat nur
                // dessen Rest vor sich; der naechste Block ist da, lange bevor die Runde zu Ende
                // ist — und gehoert sofort hinaus, solange der veroeffentlichte Vorrat knapp ist
                // und der neue Block ihn vergroessert.
                let knapp = neu
                    && !kritisch_jetzt
                    && kopf.is_some_and(|k| {
                        let ist = vorrat_frames(
                            &stand.veroeffentlicht,
                            k.position,
                            stand.frames,
                            k.schleife,
                        );
                        let soll = vorrat_frames(
                            &stand.vorhalt.belegung(),
                            k.position,
                            stand.frames,
                            k.schleife,
                        );
                        ist < VORRAT_VERSANDBEREIT_FRAMES && soll > ist
                    });
                drop(stand);
                if neu {
                    *veroeffentlichung_offen = true;
                }
                if kritisch_jetzt || knapp {
                    kritisch_gemeldet |= kritisch_jetzt;
                    versuche_veroeffentlichen(state, deck, griff, veroeffentlichung_offen);
                }
            }
            Err(fehler) => {
                let mut stand = griff.stand();
                stand.vorhalt.block_fehlgeschlagen(wunsch);
                match fehler {
                    Brokerfehler::Abgebrochen
                    | Brokerfehler::Ueberholt
                    | Brokerfehler::Abgewiesen(
                        Ablehnung::UeberholteAbsicht | Ablehnung::Abgebrochen,
                    ) => {
                        // Ueberholt: keine Strafe; die naechste Runde plant neu.
                    }
                    fehler if block_voll(&fehler) => {
                        // Die Warteschlange oder der Cache ist voll — das ist
                        // kein Fehler der Quelle. Den Rest der Runde
                        // zurueckgeben; der naechste Takt versucht es wieder.
                        for rest in &wuensche[i + 1..] {
                            stand.vorhalt.block_fehlgeschlagen(*rest);
                        }
                        return Ausgang::Fertig;
                    }
                    fehler => {
                        let slot = usize::from(wunsch.slot);
                        stand.slot_fehler[slot] = stand.slot_fehler[slot].saturating_add(1);
                        let fehlschlaege = stand.slot_fehler[slot];
                        stand.slot_ruhe[slot] = Some(Instant::now() + wiederholpause(fehlschlaege));
                        if !stand.fehler_gemeldet {
                            warn!(
                                deck = ?deck,
                                generation = stand.generation,
                                %fehler,
                                "Deck-PCM-Fenster noch nicht bereit"
                            );
                            stand.fehler_gemeldet = true;
                        }
                        if fehlschlaege == AUFGABE_NACH {
                            warn!(
                                deck = ?deck,
                                generation = stand.generation,
                                von_frame = wunsch.von_frame,
                                "Deck-PCM-Block aufgegeben: keine weiteren Versuche bis zur naechsten Absicht"
                            );
                            // Nicht nur ins Log: Die Oberfläche erfährt es.
                            stand.block_aufgegeben(wunsch.von_frame, &fehler);
                        }
                        if kritisch.contains(&wunsch.von_frame) {
                            // Ohne den Block am Kopf nuetzt der Rest nichts.
                            for rest in &wuensche[i + 1..] {
                                stand.vorhalt.block_fehlgeschlagen(*rest);
                            }
                            return Ausgang::Fertig;
                        }
                    }
                }
            }
        }
    }
    Ausgang::Fertig
}

/// Baut das Fenster und stellt es in den Ring, wenn Aenderungen offen sind.
/// Bei vollem Ring bleibt der Steuerpfad Besitzer des Kastens; der naechste
/// Versuch kommt mit der naechsten Runde. Im Callback wird hier nichts
/// freigegeben.
fn versuche_veroeffentlichen(
    state: &AppState,
    deck: DeckId,
    griff: &DeckStreamGriff,
    offen: &mut bool,
) {
    if !*offen || !state.ist_deck_stream(deck, griff) {
        return;
    }
    let fenster = momentaufnahme(griff);
    let audio = state.audio();
    let Some(audio) = audio.as_ref() else {
        return;
    };
    if audio.sende(AudioBefehl::DeckStreamFenster(deck, fenster)) {
        *offen = false;
    }
}

/// Aktualisiert Loopsemantik und Cursor, markiert fehlende Slots fuer Retry
/// und gibt nur die jetzt noetigen Brokerwuensche heraus — in der Reihenfolge,
/// in der sie gebraucht werden: erst, was am Kopf fuer „bereit" da sein muss.
///
/// Wuensche, die ein spaeterer Plan ueberschrieben hat, fallen weg. Slots in
/// der Wiederholpause oder nach der Aufgabe ruhen; ruht ein kritischer
/// Block, bleibt die ganze Runde leer — ohne ihn nuetzte nichts davon, und ein
/// Fenster ohne den Kopf wuerde die alte Stelle aus dem Callback nehmen.
fn plane(griff: &DeckStreamGriff, kopf: Kopf, jetzt: Instant) -> Runde {
    let mut stand = griff.stand();
    let generation = stand.generation;
    let cursor = stand.cursor_bestimmen(kopf.position, kopf.am_ende, jetzt);
    let mut wuensche = Vec::new();
    let mut plan_geaendert = false;
    let mut neu_belegt: Vec<usize> = Vec::new();

    if stand.schleife != kopf.schleife
        && let Ok(mut plan) = stand.vorhalt.steuerung_mut().setze_schleife(kopf.schleife)
    {
        praegung(&mut plan, generation);
        plan_geaendert = true;
        neu_belegt.extend(plan.wuensche.iter().map(|w| usize::from(w.slot)));
        wuensche.extend(plan.wuensche.iter().copied());
        stand.vorhalt.plan_uebernehmen(&plan);
        stand.schleife = kopf.schleife;
    }

    let mut plan = stand.vorhalt.steuerung_mut().cursor_fortschreiben(cursor);
    plan_geaendert |= !plan.wuensche.is_empty() || !plan.freigeben.is_empty();
    praegung(&mut plan, generation);
    neu_belegt.extend(plan.wuensche.iter().map(|w| usize::from(w.slot)));
    wuensche.extend(plan.wuensche.iter().copied());
    stand.vorhalt.plan_uebernehmen(&plan);
    // Ein neu belegter Slot beginnt ohne die Fehlerlast seines alten Blocks.
    for slot in neu_belegt {
        stand.slot_fehler[slot] = 0;
        stand.slot_ruhe[slot] = None;
    }

    // Fehlgeschlagene Anfragen werden mit einer frischen monotonen Absicht
    // erneut geplant. Doppelte Wuensche aus Loop- und Cursorplan werden beim
    // Uebernehmen ohnehin auf ihren aktuell erwarteten Slot geprueft.
    let mut retries = stand.vorhalt.fehlende_neu_anfordern();
    praegung(&mut retries, generation);
    wuensche.extend(retries.wuensche.iter().copied());
    stand.vorhalt.plan_uebernehmen(&retries);

    let kritisch = stand.vorhalt.steuerung_mut().kritische();
    let mut behalten = Vec::with_capacity(wuensche.len());
    let mut blockiert = false;
    for wunsch in wuensche {
        if !stand.vorhalt.wunsch_gilt(wunsch) {
            continue;
        }
        let slot = usize::from(wunsch.slot);
        let ruht = stand.slot_fehler[slot] >= AUFGABE_NACH
            || stand.slot_ruhe[slot].is_some_and(|bis| jetzt < bis);
        if ruht {
            // Zurueckgeben: Nach der Pause kommt der Slot als Retry wieder.
            stand.vorhalt.block_fehlgeschlagen(wunsch);
            blockiert |= kritisch.contains(&wunsch.von_frame);
        } else {
            behalten.push(wunsch);
        }
    }
    if blockiert {
        for wunsch in behalten.drain(..) {
            stand.vorhalt.block_fehlgeschlagen(wunsch);
        }
    }
    // Stabil: Die kritischen zuerst, in der Reihenfolge der Kritischen; der Rest in
    // Hoerreihenfolge am Kopf, auch ueber die Grenze zwischen Cursorplan und
    // Wiederholungen hinweg.
    stand
        .vorhalt
        .steuerung_mut()
        .sortiere_nach_hoerrang(&mut behalten);
    Runde {
        quelle: stand.quelle.clone(),
        wuensche: behalten,
        kritisch,
        blockiert,
        plan_geaendert,
    }
}

/// Der Broker merkt Absichten ueber mehrere Quellen eines Decks hinweg. Die
/// lokale Slotgeneration wird deshalb mit der monotonen Ladegeneration zu
/// einer praktisch eindeutigen Zahl verbunden. So kann Quelle 2 die noch
/// laufende Blockarbeit von Quelle 1 wirklich ersetzen.
fn praegung(plan: &mut Vorhalteplan, ladegeneration: u64) {
    let major = ladegeneration.min(u64::from(u32::MAX));
    for wunsch in &mut plan.wuensche {
        let minor = wunsch.absicht_generation.min(u64::from(u32::MAX));
        wunsch.absicht_generation = ((major << 32) | minor).max(1);
    }
}

async fn block_mit_kapazitaetsretry(
    broker: &Laufzeitbroker,
    quelle: PcmQuelle,
    wunsch: Blockwunsch,
) -> Result<crate::ressourcen::RessourcenLeihe<crate::ressourcen::pcm_stream::PcmBlock>, Brokerfehler>
{
    for versuch in 0..80 {
        match block_anfordern(broker, quelle.clone(), wunsch).await {
            Ok(block) => return Ok(block),
            Err(
                fehler @ Brokerfehler::Abgewiesen(
                    Ablehnung::WarteschlangeVoll
                    | Ablehnung::KlassenwarteschlangeVoll
                    | Ablehnung::VerbraucherlisteVoll,
                ),
            ) if versuch < 79 => {
                let _ = fehler;
                tokio::time::sleep(Duration::from_millis(25)).await;
            }
            Err(fehler) => return Err(fehler),
        }
    }
    unreachable!("die begrenzte Retrieschleife gibt im letzten Durchlauf zurueck")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ressourcen::pcm_stream::Quelleninfo;

    fn schreibe_test_wav(pfad: &std::path::Path, frames: usize) {
        let daten = frames * 4;
        let mut bytes = Vec::with_capacity(44 + daten);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((36 + daten) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&44_100u32.to_le_bytes());
        bytes.extend_from_slice(&(44_100u32 * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(daten as u32).to_le_bytes());
        for n in 0..frames {
            let wert = (std::f32::consts::TAU * 128.0 * n as f32 / 44_100.0).sin() * 0.4;
            let probe = (wert * 32_767.0) as i16;
            bytes.extend_from_slice(&probe.to_le_bytes());
            bytes.extend_from_slice(&probe.to_le_bytes());
        }
        std::fs::write(pfad, bytes).unwrap();
    }

    /// Ein Abschnitt der Messquelle: Dauer, Tempo und Akkordgrundton.
    ///
    /// `None` beim Tempo heisst „kein Schlag", `None` beim Grundton „kein
    /// Ton". Ein Abschnitt ohne beides bekommt leises Rauschen — eine
    /// digital exakte Null waere kein realistisches Intro und wuerde den
    /// Onset-Detektor anders behandeln als eine echte Aufnahme.
    type Abschnitt = (f64, Option<f64>, Option<f64>);

    /// Baut eine mehrteilige Quelle als 16-Bit-Stereo-WAV.
    ///
    /// Der Kick ist derselbe wie in `analyze::tests::kicktrack` (abklingender
    /// Sinus von 195 auf 45 Hz), der Akkord ein Dur-Dreiklang aus drei
    /// Sinustoenen. Beides absichtlich selbst gebaut statt aus einer
    /// Testdatei geladen: Was gemessen wird, muss bekannt sein.
    fn schreibe_messquelle(pfad: &std::path::Path, fs: u32, abschnitte: &[Abschnitt]) {
        let mut mono: Vec<f32> = Vec::new();
        let mut zufall = 88_172_645u64;
        for &(dauer_s, bpm, grundton) in abschnitte {
            let n = (dauer_s * f64::from(fs)) as usize;
            let basis = mono.len();
            mono.resize(basis + n, 0.0);
            if let Some(hz) = grundton {
                for (i, wert) in mono[basis..].iter_mut().enumerate() {
                    let t = i as f64 / f64::from(fs);
                    let mut x = 0.0;
                    for halbton in [0.0, 4.0, 7.0] {
                        let f = hz * 2f64.powf(halbton / 12.0);
                        x += (std::f64::consts::TAU * f * t).sin();
                    }
                    *wert += (x * 0.09) as f32;
                }
            }
            if let Some(bpm) = bpm {
                let abstand = f64::from(fs) * 60.0 / bpm;
                let mut schlag = 0.0f64;
                while (schlag * abstand) < n as f64 {
                    let start = basis + (schlag * abstand).round() as usize;
                    for k in 0..(fs as usize / 4) {
                        if start + k >= mono.len() {
                            break;
                        }
                        let t = k as f32 / fs as f32;
                        let huelle = (-t * 28.0).exp();
                        let hoehe = 150.0 * (-t * 40.0).exp() + 45.0;
                        mono[start + k] += (std::f32::consts::TAU * hoehe * t).sin() * huelle * 0.8;
                    }
                    schlag += 1.0;
                }
            }
            if bpm.is_none() && grundton.is_none() {
                for wert in &mut mono[basis..] {
                    zufall = zufall
                        .wrapping_mul(6_364_136_223_846_793_005)
                        .wrapping_add(1_442_695_040_888_963_407);
                    let u = ((zufall >> 33) as f32) / ((1u32 << 31) as f32) - 1.0;
                    *wert += u * 0.0006;
                }
            }
        }

        let daten = mono.len() * 4;
        let mut bytes = Vec::with_capacity(44 + daten);
        bytes.extend_from_slice(b"RIFF");
        bytes.extend_from_slice(&((36 + daten) as u32).to_le_bytes());
        bytes.extend_from_slice(b"WAVEfmt ");
        bytes.extend_from_slice(&16u32.to_le_bytes());
        bytes.extend_from_slice(&1u16.to_le_bytes());
        bytes.extend_from_slice(&2u16.to_le_bytes());
        bytes.extend_from_slice(&fs.to_le_bytes());
        bytes.extend_from_slice(&(fs * 4).to_le_bytes());
        bytes.extend_from_slice(&4u16.to_le_bytes());
        bytes.extend_from_slice(&16u16.to_le_bytes());
        bytes.extend_from_slice(b"data");
        bytes.extend_from_slice(&(daten as u32).to_le_bytes());
        for wert in mono {
            let probe = (wert.clamp(-1.0, 1.0) * 32_000.0) as i16;
            bytes.extend_from_slice(&probe.to_le_bytes());
            bytes.extend_from_slice(&probe.to_le_bytes());
        }
        std::fs::write(pfad, bytes).unwrap();
    }

    fn zeile(name: &str, analyse: Option<crate::analyze::Analyse>) -> String {
        match analyse {
            None => format!("{name}: keine Analyse"),
            Some(a) => format!(
                "{name}: bpm {:.2} staerke {:.3} belegt {} anker {:.4}s beats {} \
                 residuen {:.1}ms tonart {} dauer {}ms",
                a.grid.bpm(),
                a.staerke,
                a.tempo_belegt(),
                a.grid.anchor_s,
                a.beats,
                a.residuen_ms,
                a.tonart.map_or("-".to_string(), |t| t.camelot()),
                a.dauer_ms
            ),
        }
    }

    /// Aufruf:
    /// `cargo test --all -- messung_analysefenster --ignored --nocapture`
    #[test]
    #[ignore = "Messlauf: schreibt 55 MiB WAV und dekodiert sie ganz"]
    fn messung_analysefenster_gegen_ganze_datei() {
        let ordner = crate::testordner::Testordner::neu("analysefenster");
        // C-Dur: 261,626 Hz. Fis-Dur fuer die Modulation: 369,994 Hz.
        let faelle: [(&str, Vec<Abschnitt>); 3] = [
            (
                "a-langes-intro",
                vec![(30.0, None, None), (60.0, Some(128.0), Some(261.626))],
            ),
            (
                "b-tempowechsel",
                vec![
                    (25.0, Some(120.0), Some(261.626)),
                    (65.0, Some(140.0), Some(369.994)),
                ],
            ),
            ("c-kontrolle", vec![(180.0, Some(128.0), Some(261.626))]),
        ];
        for (name, abschnitte) in faelle {
            let pfad = ordner.join(format!("{name}.wav"));
            schreibe_messquelle(&pfad, 44_100, &abschnitte);
            let meta = crate::ressourcen::wellenfenster::metadaten(&pfad).unwrap();
            let frames = meta.frames.unwrap_or(0);
            let mut nie = || false;
            let fenster = analyse_fenster(
                &pfad,
                frames.min(crate::ressourcen::wellenfenster::PCM_FENSTER_FRAMES_MAX),
                &mut nie,
            )
            .unwrap();
            println!(
                "== {name}: {frames} Frames gesamt ({:.1}s), Fenster {} Frames ({:.1}s)",
                frames as f64 / 44_100.0,
                fenster.frames(),
                fenster.frames() as f64 / 44_100.0
            );
            println!(
                "   {}",
                zeile(
                    "Deckfenster (echter Decode)",
                    crate::analyze::analysiere(&fenster)
                )
            );
            drop(fenster);

            // Ab hier wird ein Volldecode in Ausschnitte zerlegt. Die
            // Kontrolle steht in der Zeile darueber: Der Ausschnitt ueber
            // 1.048.576 Frames muss dieselben Zahlen liefern wie der echte
            // begrenzte Decode, sonst misst das Verfahren etwas anderes.
            let ganz = crate::decode::lade(&pfad).unwrap();
            for sekunden in [23.8, 45.0, 60.0, 90.0, 120.0] {
                let anzahl = (sekunden * 44_100.0) as usize;
                if anzahl > ganz.frames() {
                    continue;
                }
                let teil = ausschnitt(&ganz, 0, anzahl);
                println!(
                    "   {}",
                    zeile(
                        &format!("0..{sekunden:>5.1}s"),
                        crate::analyze::analysiere(&teil)
                    )
                );
            }
            println!(
                "   {}",
                zeile("ganze Datei", crate::analyze::analysiere(&ganz))
            );
        }
    }

    /// Ein Intro ohne Schlag darf das Tempo nicht verdecken: Ein zu kurzes Analysefenster findet nichts, das Fenster
    /// des Decks reicht bis in den Beat. Beide Haelften sind noetig.
    ///
    /// Die lange Haelfte laeuft ueber den echten Deckweg, nicht ueber
    /// einen Ausschnitt: Sonst wuerde der Test eine Rechnung pruefen statt
    /// den Weg, den ein geladenes Deck geht.
    #[test]
    fn ein_langes_intro_liegt_im_analysefenster_des_decks() {
        let ordner = crate::testordner::Testordner::neu("langes-intro");
        let pfad = ordner.join("langes-intro.wav");
        schreibe_messquelle(
            &pfad,
            44_100,
            &[(30.0, None, None), (60.0, Some(128.0), Some(261.626))],
        );
        let frames = crate::ressourcen::wellenfenster::metadaten(&pfad)
            .unwrap()
            .frames
            .unwrap_or(0);
        assert!(
            frames > crate::ressourcen::wellenfenster::PCM_FENSTER_FRAMES_MAX,
            "{frames} Frames"
        );
        assert!(frames <= ANALYSE_FENSTER_FRAMES_MAX, "{frames} Frames");

        let ganz = crate::decode::lade(&pfad).unwrap();
        let alt = ausschnitt(
            &ganz,
            0,
            crate::ressourcen::wellenfenster::PCM_FENSTER_FRAMES_MAX as usize,
        );
        let kurz = crate::analyze::analysiere(&alt);
        assert!(
            kurz.is_none_or(|a| !a.tempo_belegt() && a.tonart.is_none()),
            "die ersten 23,8 s dieses Tracks liefern ein belegtes Tempo oder eine Tonart - dann misst der Test nichts"
        );

        // Die zweite Haelfte: der echte Deckweg sieht die ganzen 90 s und findet Tempo und
        // Tonart.
        let mut nie = || false;
        let heute = analyse_fenster(&pfad, frames, &mut nie).unwrap();
        assert_eq!(
            heute.frames() as u64,
            frames.min(ANALYSE_FENSTER_FRAMES_MAX),
            "das Analysefenster des Decks ist nicht mehr 90 s"
        );
        let deck = crate::analyze::analysiere(&heute).expect("der Deckweg ergibt eine Analyse");
        assert!(
            deck.tempo_belegt() && (deck.grid.bpm() - 128.0).abs() < 1.0,
            "der Deckweg liefert {:.2} BPM (staerke {:.3}) statt 128",
            deck.grid.bpm(),
            deck.staerke
        );
        assert_eq!(
            deck.tonart.map(|t| t.camelot()),
            Some("8B".to_string()),
            "der Deckweg liefert nicht C-Dur"
        );
        drop(heute);

        let neunzig = ausschnitt(&ganz, 0, 90 * 44_100);
        let lang = crate::analyze::analysiere(&neunzig).expect("90 s ergeben eine Analyse");
        let voll = crate::analyze::analysiere(&ganz).expect("die ganze Datei ergibt eine Analyse");
        assert!(
            lang.tempo_belegt() && (lang.grid.bpm() - 128.0).abs() < 1.0,
            "90 s liefern {:.2} BPM (staerke {:.3}) statt 128",
            lang.grid.bpm(),
            lang.staerke
        );
        assert_eq!(
            lang.tonart.map(|t| t.camelot()),
            Some("8B".to_string()),
            "90 s liefern nicht mehr C-Dur"
        );
        assert!(
            (lang.grid.bpm() - voll.grid.bpm()).abs() < 0.01
                && lang.tonart.map(|t| t.camelot()) == voll.tonart.map(|t| t.camelot()),
            "90 s und ganze Datei weichen voneinander ab: {:.3} BPM / {:?} \
             gegen {:.3} BPM / {:?}",
            lang.grid.bpm(),
            lang.tonart.map(|t| t.camelot()),
            voll.grid.bpm(),
            voll.tonart.map(|t| t.camelot())
        );
    }

    /// Ein Ausschnitt desselben Puffers — fuer den Fenstervergleich.
    fn ausschnitt(
        voll: &crate::decode::TrackPuffer,
        von: usize,
        anzahl: usize,
    ) -> crate::decode::TrackPuffer {
        let anzahl = anzahl.min(voll.frames().saturating_sub(von));
        let mut pcm = Vec::with_capacity(anzahl * 2);
        for i in von..von + anzahl {
            let (links, rechts) = voll.frame(i);
            pcm.push(links);
            pcm.push(rechts);
        }
        crate::decode::TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 44_100, anzahl)
    }

    #[test]
    fn ladegeneration_praegt_lokale_slotabsicht_monoton() {
        let mut vorhalt = StreamVorhalt::neu(
            0,
            Quelleninfo {
                abtastrate: 48_000,
                kanaele: 2,
                frames: Some(96_000),
            },
        )
        .unwrap();
        let mut alt = vorhalt.steuerung_mut().cursor_fortschreiben(0);
        praegung(&mut alt, 7);
        let a = alt.wuensche[0].absicht_generation;

        let mut neu_vorhalt = StreamVorhalt::neu(
            0,
            Quelleninfo {
                abtastrate: 48_000,
                kanaele: 2,
                frames: Some(96_000),
            },
        )
        .unwrap();
        let mut neu = neu_vorhalt.steuerung_mut().cursor_fortschreiben(0);
        praegung(&mut neu, 8);
        assert!(neu.wuensche[0].absicht_generation > a);
    }

    /// Der Dekodiernachweis entsteht in der Quellenprobe und muss den Weg
    /// durch den Broker-Cache heil ueberstehen — nur dann kann `lade_track`
    /// ihn ins `trackLoaded` schreiben. Eine heile WAV traegt weder Delay noch
    /// Padding noch einen Hinweis; das ist zugleich die Kontrolle, dass hier
    /// nichts erfunden wird.
    #[tokio::test]
    async fn die_quellenprobe_reicht_den_dekodiernachweis_durch() {
        let ordner = crate::testordner::Testordner::neu("dekodiernachweis");
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav(&pfad, 4_410);
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();

        let quelle =
            quelle_anfordern_mit_abbruch(&state, pfad, Jobklasse::HoerbaresVorladen, None, || {
                false
            })
            .await
            .unwrap();
        assert_eq!(quelle.nachweis().enc_delay, 0);
        assert_eq!(quelle.nachweis().enc_padding, 0);
        assert_eq!(quelle.nachweis().hinweis, None);
        assert!(
            quelleninfo_bytes(&quelle) >= size_of::<PcmQuelle>() as u64,
            "die Brokerbilanz zaehlt die Quelle samt ihrer Zeichenketten"
        );
    }

    #[tokio::test]
    async fn deck_und_stapel_teilen_quellen_und_analyseidentitaet() {
        let ordner = crate::testordner::Testordner::neu("analyseidentitaet");
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav(&pfad, 44_100);
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();

        let deck_quelle = quelle_anfordern_mit_abbruch(
            &state,
            pfad.clone(),
            Jobklasse::HoerbaresVorladen,
            None,
            || false,
        )
        .await
        .unwrap();
        let stapel_quelle =
            quelle_anfordern_mit_abbruch(&state, pfad, Jobklasse::Analyse, None, || false)
                .await
                .unwrap();
        assert_eq!(deck_quelle.schluessel(), stapel_quelle.schluessel());

        let deck_analyse = analyse_anfordern_mit_abbruch(&state, deck_quelle, None, || false)
            .await
            .unwrap();
        let stapel_analyse = analyse_anfordern_mit_abbruch(&state, stapel_quelle, None, || false)
            .await
            .unwrap();
        assert!(Arc::ptr_eq(
            &deck_analyse.leihe.geteilter_wert(),
            &stapel_analyse.leihe.geteilter_wert()
        ));
        // Eine Sekunde WAV ist kuerzer als das Analysefenster: Es gibt
        // nichts zu melden, und genau dann bleibt das Feld leer.
        assert_eq!(deck_analyse.fenster_s, None);
    }

    /// Ob ein anderes Programm in die Datei schreiben koennte: `Some(32)` ist
    /// `ERROR_SHARING_VIOLATION`, die Datei ist gehalten; `None` heisst, das Oeffnen ist gelungen.
    #[cfg(windows)]
    fn schreiben_scheitert_mit(pfad: &std::path::Path) -> Option<i32> {
        std::fs::OpenOptions::new()
            .write(true)
            .open(pfad)
            .err()
            .and_then(|fehler| fehler.raw_os_error())
    }

    /// Der Worker haelt die Datei, bis er endet, auch wenn der Aufrufer vorher geht (Entladen, ein
    /// neuer Ladeauftrag, eine Stapelabsicht, die verfaellt).
    ///
    /// Ein Tor mitten im Lesen haelt den Worker an, der Aufrufer bricht ab (sein Abbruchsignal, wie
    /// ein neuer Ladeauftrag es setzt), ein Schreiber versucht die Quelle zu oeffnen: gesperrt.
    #[cfg(windows)]
    async fn analyse_haelt_die_datei_bis_workerende(wer: &str, mit_deckanker: bool) {
        use crate::ressourcen::haltepunkt;
        use std::sync::atomic::AtomicBool;

        let ordner = crate::testordner::Testordner::neu(&format!("lease-analyse-{wer}"));
        let pfad = ordner.join(format!("lease-analyse-{wer}.wav"));
        schreibe_test_wav(&pfad, 44_100);
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        // Die Quelle tritt in die Analyse ein, ohne dass der Test eine Kopie behaelt: Mit
        // Deckanker haelt allein sie die Lease (das Deck ist „entladen“), ohne ihn nimmt die
        // Analyse fuer ihre Dauer eine eigene (Stapel).
        let quelle = if mit_deckanker {
            let (quelle, anker) = quelle_gehalten_anfordern(
                &state,
                pfad.clone(),
                Jobklasse::HoerbaresVorladen,
                None,
                || false,
            )
            .await
            .unwrap();
            quelle.mit_anker(anker)
        } else {
            quelle_anfordern_mit_abbruch(&state, pfad.clone(), Jobklasse::Analyse, None, || false)
                .await
                .unwrap()
        };
        let tor = haltepunkt::schliessen(&pfad);
        let abbruch = Arc::new(AtomicBool::new(false));
        let aufrufer = {
            let state = Arc::clone(&state);
            let abbruch = Arc::clone(&abbruch);
            tokio::spawn(async move {
                analyse_anfordern_mit_abbruch(&state, quelle, None, move || {
                    abbruch.load(Ordering::Acquire)
                })
                .await
                .map(|_| ())
            })
        };
        let steht =
            tokio::task::block_in_place(|| tor.warte_bis_ein_leser_steht(Duration::from_secs(10)));
        assert!(steht, "{wer}: der Worker erreicht das Tor nie");

        // Der Aufrufer geht (sein Abbruchsignal kommt binnen ABBRUCH_POLL an).
        abbruch.store(true, Ordering::Release);
        let ende = aufrufer.await.expect("der Aufrufer endet von selbst");
        assert_eq!(ende, Err(Brokerfehler::Abgebrochen), "{wer}");
        let waehrend = schreiben_scheitert_mit(&pfad);

        // Erst jetzt darf der Worker enden.
        tor.oeffnen();
        let broker = state.ressourcen();
        let frist = Instant::now() + Duration::from_secs(10);
        while broker.haushalt().bilanz().offen > 0 && Instant::now() < frist {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        let offen = broker.haushalt().bilanz().offen;
        let danach = schreiben_scheitert_mit(&pfad);

        assert_eq!(
            waehrend,
            Some(32),
            "{wer}: Der Aufrufer ist weg, der Worker liest noch — und ein Schreiber darf in die \
             Datei ({waehrend:?}): Die Lease gehoerte dem Aufrufer, nicht dem Worker"
        );
        assert_eq!(
            offen, 0,
            "{wer}: Der Worker endet, nachdem das Tor offen ist"
        );
        assert_eq!(
            danach, None,
            "{wer}: Nach dem Ende des Workers ist die Datei wieder frei (Kontrollfall)"
        );
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_analyse_haelt_die_datei_bis_ihr_worker_endet_beim_stapel() {
        analyse_haelt_die_datei_bis_workerende("stapel", false).await;
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn die_analyse_haelt_die_datei_bis_ihr_worker_endet_beim_deck() {
        analyse_haelt_die_datei_bis_workerende("deck", true).await;
    }

    /// Ein Deck-Stand ohne Pumpe — für die reine Rechnung am Cursor. Die Zeit kommt den
    /// Funktionen als Argument; gewartet wird nirgends.
    async fn stand_fuer_cursor(frames: usize) -> DeckStreamStand {
        // Ein Ordner je Aufruf: `Testordner` heisst nach Namen und Prozess, und die
        // Proben dieses Moduls laufen nebeneinander im selben Prozess.
        static NR: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
        let ordner = crate::testordner::Testordner::neu(&format!(
            "cursor-{}",
            NR.fetch_add(1, Ordering::Relaxed)
        ));
        let pfad = ordner.join("quelle.wav");
        schreibe_test_wav(&pfad, frames);
        let quelle = PcmQuelle::dateifassung(pfad)
            .await
            .expect("Streamquelle öffnen");
        let info = quelle.info();
        let frames = info.frames.expect("die Probe-WAV nennt ihre Länge");
        DeckStreamStand {
            generation: 1,
            quelle,
            frames,
            vorhalt: StreamVorhalt::neu(0, info).expect("Streamvorhalt"),
            schleife: None,
            fehler_gemeldet: false,
            absicht: None,
            am_ende_seit: None,
            veroeffentlicht: [None; VORHALTE_SLOTS],
            slot_fehler: [0; VORHALTE_SLOTS],
            slot_ruhe: [None; VORHALTE_SLOTS],
            aufgabe_satz: None,
        }
    }

    /// Eine Aufgabe erfährt die Oberfläche. Gibt die Pumpe einen Block nach [`AUFGABE_NACH`]
    /// Fehlschlägen auf, steht ein Satz mit Stelle und Grund im Bericht — bis eine neue Absicht die
    /// Fehlschläge zurücksetzt. Kontrolle: elf Fehlschläge sind noch keine Aufgabe, und ohne
    /// Fehlschlag gibt es keinen Satz.
    #[tokio::test]
    async fn eine_aufgabe_steht_als_satz_im_bericht_bis_zur_naechsten_absicht() {
        let mut stand = stand_fuer_cursor(3 * PCM_BLOCK_FRAMES as usize).await;
        assert_eq!(stand.aufgabe(), None, "ohne Fehlschlag kein Satz");
        stand.slot_fehler[1] = AUFGABE_NACH - 1;
        stand.block_aufgegeben(48_000, &"Quelldatei wurde waehrend des Decode geaendert");
        assert_eq!(
            stand.aufgabe(),
            None,
            "elf Fehlschläge sind noch keine Aufgabe"
        );
        stand.slot_fehler[1] = AUFGABE_NACH;
        let satz = stand.aufgabe().expect("nach der Aufgabe steht ein Satz da");
        assert!(
            satz.contains("geaendert"),
            "der Grund steht im Satz: {satz}"
        );
        assert!(satz.contains(" s "), "die Stelle steht im Satz: {satz}");
        stand.absicht_stellen(Transport::Start, 0, false, Instant::now());
        assert_eq!(
            stand.aufgabe(),
            None,
            "eine neue Absicht nimmt den Satz zurück"
        );
    }

    /// Am Ende bereitet die Pumpe den Neustart vor. Ein Deck, das gerade am Ende
    /// ankam, wird weiter am Kopf geplant — wer gleich an eine andere Stelle springt,
    /// hat nichts verschwendet; steht es [`RUHE_NACH_ENDE`] dort, plant die Pumpe ab
    /// dem Anfang, wo das nächste Play ansetzt. Verlässt das Deck das Ende, führt die
    /// Telemetrie wieder, und die Ruhe beginnt von vorn.
    #[tokio::test]
    async fn am_ende_plant_die_pumpe_nach_der_ruhe_ab_dem_anfang() {
        let mut stand = stand_fuer_cursor(3 * PCM_BLOCK_FRAMES as usize).await;
        let t0 = Instant::now();
        let ende = stand.frames - 1;
        let fast = t0 + RUHE_NACH_ENDE - Duration::from_millis(1);
        assert_eq!(
            stand.cursor_bestimmen(ende, true, t0),
            ende,
            "gerade angekommen: noch am Kopf"
        );
        assert_eq!(
            stand.cursor_bestimmen(ende, true, fast),
            ende,
            "fast so lange, wie die Ruhe dauert: noch am Kopf"
        );
        assert_eq!(
            stand.cursor_bestimmen(ende, true, t0 + RUHE_NACH_ENDE),
            0,
            "nach der Ruhe: ab dem Anfang"
        );
        assert_eq!(
            stand.cursor_bestimmen(5_000, false, t0 + RUHE_NACH_ENDE),
            5_000,
            "fort vom Ende: die Telemetrie führt"
        );
        let spaeter = t0 + RUHE_NACH_ENDE + Duration::from_millis(10);
        assert_eq!(
            stand.cursor_bestimmen(ende, true, spaeter),
            ende,
            "wieder am Ende: die Ruhe beginnt von vorn"
        );
        assert_eq!(
            stand.cursor_bestimmen(ende, true, spaeter + RUHE_NACH_ENDE),
            0
        );
    }

    /// Eine Transportabsicht führt den Cursor, bis die Telemetrie sie bestätigt oder
    /// ihre Frist um ist.
    #[tokio::test]
    async fn eine_absicht_fuehrt_den_cursor_bis_zur_bestaetigung_oder_ihrer_frist() {
        let mut stand = stand_fuer_cursor(20 * PCM_BLOCK_FRAMES as usize).await;
        let t0 = Instant::now();
        let ms = Duration::from_millis;
        // Ein Seek auf ein kaltes Ziel: Der Cursor geht dorthin, obwohl der Kopf noch steht.
        stand.absicht_stellen(Transport::Ziel(500_000), 1_000, false, t0);
        assert_eq!(stand.cursor_bestimmen(1_000, false, t0 + ms(10)), 500_000);
        // Ein Beat-Jump geht von der führenden Absicht aus, nicht vom alten Kopf.
        stand.absicht_stellen(Transport::Relativ(48_000), 1_000, false, t0 + ms(20));
        assert_eq!(stand.cursor_bestimmen(1_000, false, t0 + ms(25)), 548_000);
        // Der Kopf steht (auf 2 048 Frames genau) am Ziel: Die Telemetrie führt wieder.
        assert_eq!(stand.cursor_bestimmen(547_000, false, t0 + ms(30)), 547_000);
        assert!(stand.absicht.is_none(), "die Absicht ist bestätigt");
        // Nie bestätigt: Nach der Frist führt wieder die Telemetrie.
        let t1 = t0 + ms(100);
        stand.absicht_stellen(Transport::Ziel(600_000), 547_000, false, t1);
        assert_eq!(
            stand.cursor_bestimmen(547_000, false, t1 + ABSICHT_FRIST - ms(1)),
            600_000,
            "kurz vor ihrer Frist führt sie noch"
        );
        assert_eq!(
            stand.cursor_bestimmen(547_000, false, t1 + ABSICHT_FRIST),
            547_000,
            "nach der Frist nicht mehr"
        );
    }

    /// Ein Sprung holt den abgebrochenen Folgeblock vor den späteren.
    ///
    /// Ohne Uhr: Diese Probe baut die Lage nach (Vorhalt um Block 3, alle Wünsche bis auf den Kopf des
    /// Sprungziels zurückgegeben, Sprung auf Block 6) und prüft die Reihenfolge der Runde.
    #[tokio::test]
    async fn ein_sprung_holt_den_abgebrochenen_folgeblock_vor_den_spaeteren() {
        let b = u64::from(PCM_BLOCK_FRAMES);
        let stand = stand_fuer_cursor(24 * PCM_BLOCK_FRAMES as usize).await;
        let griff: DeckStreamGriff = Arc::new(DeckStream {
            generation: 1,
            stand: Mutex::new(stand),
            wecker: Notify::new(),
            zaehler: Arc::new(StreamZaehler::default()),
        });
        let jetzt = Instant::now();
        let kopf = |position: u64| Kopf {
            position,
            am_ende: false,
            schleife: None,
        };
        // Spiel ab 2,2 s: der Vorhalt um Block 3.
        let erste = plane(&griff, kopf(105_600), jetzt);
        let erste_bloecke: Vec<u64> = erste.wuensche.iter().map(|w| w.von_frame / b).collect();
        assert!(
            erste_bloecke.contains(&6) && erste_bloecke.contains(&7),
            "der Vorhalt um Block 3 reicht bis Block 7: {erste_bloecke:?}"
        );
        // Der Sprung kommt, während diese Runde läuft: Ihre offenen Wünsche gehen zurück.
        {
            let mut s = griff.stand();
            for w in erste.wuensche.iter().filter(|w| w.von_frame / b != 6) {
                s.vorhalt.block_fehlgeschlagen(*w);
            }
        }
        // Sprung auf 4,5 s: mitten in Block 6, also ist nur der Kopf kritisch, und der ist unterwegs.
        let zweite = plane(&griff, kopf(216_000), jetzt);
        let bloecke: Vec<u64> = zweite.wuensche.iter().map(|w| w.von_frame / b).collect();
        let vor_der_grenze = bloecke.iter().position(|&x| x == 7);
        let spaeter = bloecke.iter().position(|&x| x == 8);
        assert!(
            vor_der_grenze.is_some() && spaeter.is_some(),
            "die Runde nach dem Sprung holt Block 7 und 8: {bloecke:?}"
        );
        assert_eq!(
            bloecke.first(),
            Some(&7),
            "Block 7 (hinter dem Kopf) zuerst, dann 8, 9, 10 — nicht als Wiederholung hinten: {bloecke:?}"
        );
        let voraus: Vec<u64> = bloecke.iter().copied().filter(|&x| x >= 6).collect();
        assert!(
            voraus.windows(2).all(|p| p[0] < p[1]),
            "vor dem Kopf in Hörreihenfolge: {bloecke:?}"
        );
    }

    async fn griff_ueber_bloecke(bloecke: usize) -> DeckStreamGriff {
        Arc::new(DeckStream {
            generation: 1,
            stand: Mutex::new(stand_fuer_cursor(bloecke * PCM_BLOCK_FRAMES as usize).await),
            wecker: Notify::new(),
            zaehler: Arc::new(StreamZaehler::default()),
        })
    }

    /// Die Pumpe geht von der Stelle aus, von der auch das Deck ausgeht. Unter Key-Lock hört man noch das Ende einer
    /// Schleife, während der Kopf schon wieder vorn liest; genau dann kommt „Schleife aus“ oder Play. Kontrolle:
    /// Von der gehörten Stelle aus plant sie am Schleifenende, und der Block am Kopf fehlt.
    #[tokio::test]
    async fn schleife_aus_an_der_naht_haelt_den_block_am_lesekopf() {
        let b = u64::from(PCM_BLOCK_FRAMES);
        let deck = DeckId::A;
        let telemetrie = crate::audio::Telemetrie::default();
        // Schleife von Block 2 bis Block 12: gehört wird 800 Frames vor ihrem Ende, gelesen 500 hinter ihrem Anfang.
        let (gehoert, kopf) = (12 * b - 800, 2 * b + 500);
        telemetrie.decks[deck.index()].setze_stelle(gehoert, kopf);
        for transport in [Transport::Schleife(None), Transport::Start] {
            let mut plaene = Vec::new();
            for position in [transport.ausgangsstelle(&telemetrie, deck), gehoert] {
                let griff = griff_ueber_bloecke(20).await;
                griff.transport(transport, position, false);
                let runde = plane(&griff, kopf_aus(&telemetrie, deck), Instant::now());
                plaene.push(runde.wuensche.iter().any(|w| w.von_frame == 2 * b));
            }
            assert_eq!(plaene, [true, false], "{transport:?}: jetzt, Kontrolle");
        }
        // Beat-Jump und Beatloop zählt das Deck selbst ab der gehörten Stelle.
        for transport in [
            Transport::Relativ(-48_000),
            Transport::Beatloop(12 * b, 14 * b),
        ] {
            assert_eq!(transport.ausgangsstelle(&telemetrie, deck), gehoert);
        }
    }

    /// In einen Beatloop läuft das Deck hinein, ohne seinen Block zu verlieren: Der Kopf steht im Block vor dem Anfang
    /// der Schleife. Kontrolle: Mit der Schleife geplant nennt der Plan nur deren Blöcke; niemand holt den am Kopf
    /// zurück.
    #[tokio::test]
    async fn vor_einem_beatloop_bleibt_der_block_am_kopf_im_fenster() {
        let b = u64::from(PCM_BLOCK_FRAMES);
        let deck = DeckId::A;
        let (von, bis) = (3 * b + 4_000, 5 * b);
        let kopf = 3 * b - 3_000;
        let telemetrie = crate::audio::Telemetrie::default();
        let stand = &telemetrie.decks[deck.index()];
        stand.setze_stelle(kopf, kopf);
        stand.loop_von.store(von, Ordering::Relaxed);
        stand.loop_bis.store(bis, Ordering::Relaxed);
        stand.loop_an.store(true, Ordering::Relaxed);
        let (_, transport) = transport_aus_befehl(&AudioBefehl::DeckBeatloop(deck, von, bis))
            .expect("ein Beatloop ist ein Transportbefehl");

        let griff = griff_ueber_bloecke(12).await;
        let jetzt = Instant::now();
        griff.transport(
            transport,
            transport.ausgangsstelle(&telemetrie, deck),
            false,
        );
        let runde = plane(&griff, kopf_aus(&telemetrie, deck), jetzt);
        assert_eq!(runde.kritisch, [2 * b], "mit der Absicht");
        assert!(runde.wuensche.iter().any(|w| w.von_frame == 2 * b));
        assert!(runde.wuensche.iter().any(|w| w.von_frame == 3 * b));
        let runde = plane(
            &griff,
            kopf_aus(&telemetrie, deck),
            jetzt + ABSICHT_FRIST * 2,
        );
        assert_eq!(runde.kritisch, [2 * b], "danach");

        // Ein Bereich weiter vorn oder hinter dem Kopf: Das Deck geht um ganze Längen hinein, dorthin muss der Vorhalt.
        for (kopf, cursor) in [(3 * b + 500, 7 * b + 500), (11 * b + 9, 7 * b + 9)] {
            let griff = griff_ueber_bloecke(12).await;
            griff.transport(Transport::Beatloop(6 * b, 8 * b), kopf, false);
            let absicht = griff.stand().absicht.expect("Absicht");
            assert_eq!(absicht.cursor, cursor, "Kopf {kopf}");
        }

        // Sobald der Kopf in der Schleife liest, gilt sie.
        stand.setze_stelle(von - 900, von + 100);
        assert_eq!(
            kopf_aus(&telemetrie, deck).schleife,
            Framebereich::neu(von, bis).ok()
        );

        let griff = griff_ueber_bloecke(12).await;
        let mit_schleife = Kopf {
            position: kopf,
            am_ende: false,
            schleife: Framebereich::neu(von, bis).ok(),
        };
        let runde = plane(&griff, mit_schleife, jetzt);
        assert!(!runde.kritisch.contains(&(2 * b)), "Kontrolle");
        assert!(!runde.wuensche.iter().any(|w| w.von_frame == 2 * b));
    }

    /// Ob die Pumpe in der nächsten Zeit einen Weckruf bekam (ein gespeicherter
    /// `Notify`-Weckruf wird dabei verbraucht).
    async fn wurde_geweckt(griff: &DeckStream) -> bool {
        tokio::time::timeout(Duration::from_millis(20), griff.wecker.notified())
            .await
            .is_ok()
    }

    /// Play nach einem Seek hat dem Plan nichts Neues zu sagen; ein zweiter Weckruf
    /// bräche die Arbeit der laufenden Runde ab, und der Block, den die Pumpe gerade
    /// holte, müsste von vorn angefordert werden. Jede Absicht, die den Cursor
    /// verschiebt — ein anderes Ziel, ein Beat-Jump, Stop, eine Schleife —, weckt.
    #[tokio::test]
    async fn play_nach_einem_seek_weckt_die_pumpe_nicht_noch_einmal() {
        let stand = stand_fuer_cursor(20 * PCM_BLOCK_FRAMES as usize).await;
        let griff = DeckStream {
            generation: 1,
            stand: Mutex::new(stand),
            wecker: Notify::new(),
            zaehler: Arc::new(StreamZaehler::default()),
        };
        griff.transport(Transport::Ziel(300_000), 1_000, false);
        assert!(wurde_geweckt(&griff).await, "ein neues Ziel weckt");
        griff.transport(Transport::Start, 1_000, false);
        assert!(
            !wurde_geweckt(&griff).await,
            "Play nach dem Seek hat demselben Cursor nichts hinzuzufügen"
        );
        griff.transport(Transport::Ziel(300_000), 1_000, false);
        assert!(
            !wurde_geweckt(&griff).await,
            "dasselbe Ziel noch einmal ebenso wenig"
        );
        griff.transport(Transport::Ziel(400_000), 1_000, false);
        assert!(wurde_geweckt(&griff).await, "ein anderes Ziel weckt");
        griff.transport(Transport::Relativ(96_000), 1_000, false);
        assert!(wurde_geweckt(&griff).await, "ein Beat-Jump weckt");
        griff.transport(Transport::Schleife(Some((100_000, 200_000))), 1_000, false);
        assert!(wurde_geweckt(&griff).await, "eine Schleife weckt immer");
        griff.transport(Transport::Stopp, 1_000, false);
        assert!(wurde_geweckt(&griff).await, "Stop weckt");
    }

    /// Sechzehn Decks halten je sechs Blöcke gepinnt. Echte Fehler bleiben Fehler.
    #[test]
    fn ein_voller_cache_ist_ein_platzmangel_und_kein_quellenfehler() {
        use crate::ressourcen::CacheAblehnung;
        assert!(block_voll(&Brokerfehler::Cache(
            CacheAblehnung::VollGepinnt
        )));
        assert!(block_voll(&Brokerfehler::Abgewiesen(
            Ablehnung::VerbraucherlisteVoll
        )));
        assert!(block_voll(&Brokerfehler::Abgewiesen(
            Ablehnung::KlassenwarteschlangeVoll
        )));
        // Die Gegenseite: Ein Block, der zu groß ist, eine kaputte Quelle und ein
        // abgebrochener Auftrag sind keine Platzfrage.
        assert!(!block_voll(&Brokerfehler::Cache(
            CacheAblehnung::EintragZuGross
        )));
        assert!(!block_voll(&Brokerfehler::Arbeit(Arc::from("kaputt"))));
        assert!(!block_voll(&Brokerfehler::Abgebrochen));
    }
}
