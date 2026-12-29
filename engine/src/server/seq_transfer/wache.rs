//! Quellwache je angewendeter Übergabe.
//!
//! Der Haushalt hat für `ProjektIo` vier Wartefelder und einen Lauf.
//!
//! Die Wache rechnet darum nur, wenn es einen Anlass gibt. Gespeicherte Projekte
//! melden jede Sicherung über `projektGeschrieben` — samt der neuen Revision.
//!
//! Die Wache vergleicht je Takt nur einen Zähler; steht ihr Projekt in einer
//! Meldung, übernimmt sie deren Revision, ohne die Datei zu öffnen.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant, SystemTime};

use super::{TransferMode, TransferRequest};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use crate::projekt::Project;
use crate::ressourcen::{Bedarf, Jobklasse};
use crate::server::state::AppState;

/// Der billige Takt: Zähler und Generationen vergleichen, sonst nichts.
pub(super) const TAKT: Duration = Duration::from_millis(500);
/// So oft fragt eine Projektwache Länge und Änderungszeit der Datei.
pub(super) const DATEI_TAKT: Duration = Duration::from_secs(10);
/// So oft rechnet eine Live-Wache ohne äußeren Anlass.
pub(super) const LIVE_TAKT: Duration = Duration::from_secs(5);
/// So lange teilen sich alle Wachen einer Adresse dieselbe Live-Rechnung.
const LIVE_GEMEINSAM: Duration = Duration::from_secs(1);
/// Lesepuffer der stromweisen Revision.
const PUFFER: usize = 64 * 1024;
const MIB: u64 = 1024 * 1024;

#[derive(Default)]
pub(in crate::server) struct Gemeinsam {
    /// Läuft gerade ein Wachjob? Dann wartet jede andere Wache einen Takt.
    belegt: AtomicBool,
    /// Größe der zuletzt gerechneten Live-Quelle in Bytes (Bedarfsschätzung).
    letzte_groesse: AtomicU64,
    /// Je Sequenzeradresse die letzte Live-Rechnung.
    live: Mutex<Vec<LiveEintrag>>,
    jobs: AtomicU64,
}

struct LiveEintrag {
    adresse: Option<DeckId>,
    zeit: Instant,
    ergebnis: Result<(Arc<Project>, String), String>,
}

impl Gemeinsam {
    pub(super) fn jobs(&self) -> u64 {
        self.jobs.load(Ordering::Relaxed)
    }
}

/// Hält den „belegt“-Merker, solange ein Wachjob läuft.
struct Belegung<'a>(&'a AtomicBool);
impl Drop for Belegung<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::Release);
    }
}
fn belegen(merker: &AtomicBool) -> Option<Belegung<'_>> {
    merker
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| Belegung(merker))
}

/// Was eine Projektwache in einem Takt zu tun hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Tat {
    Nichts,
    /// Die Revision steht in einer Schreibmeldung der Engine.
    Revision(String),
    Lesen,
}

/// Die Entscheidung eines Takts, ohne jede Ein- oder Ausgabe.
///
/// `meldungen` sind (Name, Revision) in Schreibfolge. Eine Meldung für das
/// eigene Projekt erklärt auch eine gleichzeitig gesehene Dateiänderung.
pub(super) fn projekt_tat(
    name: &str,
    meldungen: &[(String, String)],
    verloren: bool,
    datei_geaendert: bool,
) -> Tat {
    if let Some((_, revision)) = meldungen.iter().rev().find(|(n, _)| n == name) {
        return Tat::Revision(revision.clone());
    }
    if verloren || datei_geaendert {
        Tat::Lesen
    } else {
        Tat::Nichts
    }
}

/// Dieselbe Revision wie `projekt::ablage::revision_bytes`, aber stromweise.
pub(super) struct Strom(u64);
impl Strom {
    pub(super) fn neu() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
    pub(super) fn weiter(&mut self, bytes: &[u8]) {
        for byte in bytes {
            self.0 = (self.0 ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3);
        }
    }
    pub(super) fn fertig(&self) -> String {
        format!("{:016x}", self.0)
    }
}

/// Liest die Revision einer Projektdatei, ohne sie zu dekodieren.
fn revision_der_datei(
    pfad: &std::path::Path,
    abbruch: &dyn Fn() -> bool,
) -> Result<String, String> {
    use std::io::Read;
    let datei = std::fs::File::open(pfad).map_err(|e| format!("Projekt nicht lesbar: {e}"))?;
    let mut leser = datei.take(crate::projekt::ablage::MAX_PROJECT_BYTES + 1);
    let mut puffer = vec![0u8; PUFFER];
    let mut strom = Strom::neu();
    let mut gelesen = 0u64;
    loop {
        if abbruch() {
            return Err("Quellwache abgebrochen".into());
        }
        let n = leser
            .read(&mut puffer)
            .map_err(|e| format!("Projekt nicht lesbar: {e}"))?;
        if n == 0 {
            break;
        }
        gelesen += n as u64;
        if gelesen > crate::projekt::ablage::MAX_PROJECT_BYTES {
            return Err("Projekt ist groesser als das Ladebudget von 64 MiB".into());
        }
        strom.weiter(&puffer[..n]);
    }
    Ok(strom.fertig())
}

/// Länge und Änderungszeit der Projektdatei — ein Metadatenzugriff, kein Lesen.
async fn merkmal(name: Option<&str>) -> Option<(u64, SystemTime)> {
    let pfad = crate::server::projekte::datei_von(name?)?;
    let meta = tokio::fs::metadata(&pfad).await.ok()?;
    Some((meta.len(), meta.modified().ok()?))
}

/// Ein Wachjob der Klasse `Analyse` mit realistischem Bedarf.
fn wachbedarf(bytes: u64, io: bool) -> Bedarf {
    Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: u16::from(io),
        bytes_spitze: bytes.clamp(MIB, 64 * MIB),
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

#[derive(Debug)]
pub(super) enum Ausfall {
    /// Ein anderer Wachjob läuft; der nächste Takt versucht es wieder.
    Belegt,
    /// Der Haushalt hat abgewiesen; ebenso.
    Haushalt(String),
    /// Die Quelle ist nicht lesbar.
    Quelle(String),
}

/// Rechnet die Revision einer gespeicherten Projektdatei unter dem Haushalt.
pub(super) async fn lies_revision(
    state: &Arc<AppState>,
    name: &str,
) -> Result<Option<String>, Ausfall> {
    let gemeinsam = &state.seq_transfer.1;
    let Some(_belegung) = belegen(&gemeinsam.belegt) else {
        return Err(Ausfall::Belegt);
    };
    let Some(pfad) = crate::server::projekte::datei_von(name) else {
        return Ok(None);
    };
    gemeinsam.jobs.fetch_add(1, Ordering::Relaxed);
    let ergebnis = state
        .ressourcen()
        .ausfuehren(wachbedarf(PUFFER as u64 * 2, true), move |schein| {
            if !pfad.exists() {
                return Ok(None);
            }
            revision_der_datei(&pfad, &|| schein.soll_abbrechen()).map(Some)
        })
        .await;
    match ergebnis {
        Ok(revision) => Ok(revision),
        Err(crate::ressourcen::broker::Brokerfehler::Arbeit(e)) => {
            Err(Ausfall::Quelle(e.to_string()))
        }
        Err(e) => Err(Ausfall::Haushalt(e.to_string())),
    }
}

/// Die Live-Quelle einer Adresse — einmal je Sekunde für alle Wachen.
pub(super) async fn live_quelle(
    state: &Arc<AppState>,
    adresse: Option<DeckId>,
) -> Result<(Arc<Project>, String), Ausfall> {
    let gemeinsam = &state.seq_transfer.1;
    {
        let liste = gemeinsam.live.lock().unwrap_or_else(|p| p.into_inner());
        if let Some(e) = liste
            .iter()
            .find(|e| e.adresse == adresse && e.zeit.elapsed() < LIVE_GEMEINSAM)
        {
            return e.ergebnis.clone().map_err(Ausfall::Quelle);
        }
    }
    let Some(_belegung) = belegen(&gemeinsam.belegt) else {
        return Err(Ausfall::Belegt);
    };
    gemeinsam.jobs.fetch_add(1, Ordering::Relaxed);
    // Spiegel, Migration und eine serialisierte Kopie: das Vierfache der
    // zuletzt gemessenen Größe, mindestens 8 MiB.
    let schaetzung = gemeinsam
        .letzte_groesse
        .load(Ordering::Relaxed)
        .saturating_mul(4)
        .max(8 * MIB);
    let s = Arc::clone(state);
    let ergebnis = state
        .ressourcen()
        .ausfuehren(wachbedarf(schaetzung, false), move |_| {
            super::source(&s, None, adresse).map(|(p, r)| {
                let groesse = serde_json::to_vec(&p).map_or(0, |b| b.len() as u64);
                (Arc::new(p), r, groesse)
            })
        })
        .await;
    let ergebnis = match ergebnis {
        Ok((p, r, groesse)) => {
            gemeinsam.letzte_groesse.store(groesse, Ordering::Relaxed);
            Ok((p, r))
        }
        Err(crate::ressourcen::broker::Brokerfehler::Arbeit(e)) => Err(e.to_string()),
        Err(e) => return Err(Ausfall::Haushalt(e.to_string())),
    };
    let mut liste = gemeinsam.live.lock().unwrap_or_else(|p| p.into_inner());
    liste.retain(|e| e.adresse != adresse && e.zeit.elapsed() < LIVE_GEMEINSAM);
    liste.push(LiveEintrag {
        adresse,
        zeit: Instant::now(),
        ergebnis: ergebnis.clone(),
    });
    ergebnis.map_err(Ausfall::Quelle)
}

fn stream_generation(state: &AppState) -> Option<u64> {
    state.audio().as_ref().map(|a| a.stream_generation())
}

/// Gilt diese Übergabe noch als Quelle des Zieldecks?
fn gilt_noch(state: &AppState, deck: DeckId, generation: u64) -> bool {
    state
        .seq_transfer
        .deck_source(state, deck)
        .is_some_and(|v| v["generation"] == generation)
}

/// Schickt einen Live-Abgriff erneut in den Ring (Gerätewechsel, neue Maske).
fn live_nachfuehren(
    state: &AppState,
    request: &TransferRequest,
    generation: u64,
    mask: u64,
) -> bool {
    let source = request
        .quelle
        .seq_deck
        .map_or(Seqadresse::Global, Seqadresse::Deck);
    state.in_audio_spiegel_folge(|| {
        if state.deck_generation(request.ziel.deck) != generation {
            return false;
        }
        let guard = state.audio();
        let Some(audio) = guard.as_ref() else {
            return false;
        };
        audio.sende_alle(vec![
            SeqBefehl::Transfer(request.ziel.deck, mask).an(source),
            AudioBefehl::DeckQuellMarke(request.ziel.deck, generation),
        ])
    })
}

/// Die Wache selbst. Endet, sobald das Deck eine andere Quelle trägt.
pub(super) async fn wachen(
    state: Arc<AppState>,
    id: String,
    request: TransferRequest,
    generation: u64,
) {
    let deck = request.ziel.deck;
    let name = request.quelle.projekt.clone();
    let live_modus = request.modus == TransferMode::LiveVerbinden;
    let mut zeitlinie = state.seq_zeitlinien_abonnieren();
    zeitlinie.mark_unchanged();
    let mut geschrieben = crate::server::projekte::geschrieben_stand();
    let mut datei = merkmal(name.as_deref()).await;
    let mut stream = stream_generation(&state);
    let mut maske: Option<u64> = None;
    let mut naechste_datei = Instant::now() + DATEI_TAKT;
    let mut naechste_live = Instant::now() + LIVE_TAKT;
    let mut nachholen = false;
    let mut quelle_fehlte = false;
    loop {
        let mut anlass = false;
        tokio::select! {
            _ = tokio::time::sleep(TAKT) => {}
            r = zeitlinie.changed(), if name.is_none() => {
                if r.is_err() {
                    break;
                }
                anlass = true;
            }
        }
        if !gilt_noch(&state, deck, generation) {
            break;
        }
        if let Some(name) = name.as_deref() {
            let mut meldungen = Vec::new();
            let mut verloren = false;
            if crate::server::projekte::geschrieben_stand() != geschrieben {
                let (neu, liste) = crate::server::projekte::geschrieben_seit(geschrieben);
                verloren = neu.wrapping_sub(geschrieben) as usize > liste.len();
                geschrieben = neu;
                meldungen = liste.into_iter().map(|m| (m.name, m.revision)).collect();
            }
            let mut datei_geaendert = false;
            if Instant::now() >= naechste_datei {
                naechste_datei = Instant::now() + DATEI_TAKT;
                let neu = merkmal(Some(name)).await;
                datei_geaendert = neu != datei;
                datei = neu;
            }
            match projekt_tat(name, &meldungen, verloren || nachholen, datei_geaendert) {
                Tat::Nichts => {}
                Tat::Revision(revision) => {
                    nachholen = false;
                    // Die eigene Sicherung hat Länge und Zeit verändert; das
                    // ist erklärt und braucht keine zweite Prüfung.
                    datei = merkmal(Some(name)).await;
                    state.seq_transfer.newer(&id, Some(revision));
                }
                Tat::Lesen => match lies_revision(&state, name).await {
                    Ok(revision) => {
                        nachholen = false;
                        state.seq_transfer.newer(&id, revision);
                    }
                    Err(Ausfall::Quelle(grund)) => {
                        nachholen = false;
                        state.seq_transfer.newer(&id, None);
                        state.seq_transfer.quellgrund(&id, &grund);
                    }
                    Err(Ausfall::Belegt) => nachholen = true,
                    Err(Ausfall::Haushalt(grund)) => {
                        tracing::debug!(%grund, "Quellwache verschoben");
                        nachholen = true;
                    }
                },
            }
            continue;
        }
        // Live-Quelle: ohne Zähler für Klangänderungen, darum gedrosselt.
        let neuer_stream = stream_generation(&state);
        let geraetewechsel = neuer_stream != stream;
        if !live_modus {
            // Eine Momentaufnahme hat keinen Live-Abgriff nachzuführen. Für
            // sie ist der Gerätewechsel nach diesem Prüfanlass abgearbeitet.
            stream = neuer_stream;
        }
        // Hier folgt der Spiegel: Maske null mit Grund — und sobald die Quelle wieder da ist, liest der nächste Takt
        // sie und schickt die Route neu, statt eine unveränderte Maske für schon gesendet zu halten.
        if live_modus && let Some(quelle) = request.quelle.seq_deck {
            match super::live_quelle_pruefen(&state, quelle) {
                Err(grund) => {
                    if maske != Some(0) {
                        if !live_nachfuehren(&state, &request, generation, 0) {
                            nachholen = true;
                            continue;
                        }
                        maske = Some(0);
                        stream = neuer_stream;
                        state.seq_transfer.live_stumm(&id, &grund);
                    }
                    quelle_fehlte = true;
                    continue;
                }
                Ok(()) if quelle_fehlte => {
                    quelle_fehlte = false;
                    nachholen = true;
                }
                Ok(()) => {}
            }
        }
        if !(anlass || geraetewechsel || nachholen || Instant::now() >= naechste_live) {
            continue;
        }
        naechste_live = Instant::now() + LIVE_TAKT;
        match live_quelle(&state, request.quelle.seq_deck).await {
            Ok((projekt, revision)) => {
                nachholen = false;
                state.seq_transfer.newer(&id, Some(revision.clone()));
                if live_modus {
                    let (neu, grund) = match request.select(&projekt) {
                        Ok((_, m)) => (m, None),
                        Err(grund) => (0, Some(grund)),
                    };
                    // Nachgeführt wird nur, was sich geändert hat — oder nach
                    // einem Gerätewechsel, der den Abgriff im neuen Strom braucht.
                    if geraetewechsel || maske != Some(neu) {
                        if !live_nachfuehren(&state, &request, generation, neu) {
                            // Ein voller Ring darf den Gerätewechsel nicht
                            // verbrauchen: im nächsten Takt erneut senden.
                            nachholen = true;
                            continue;
                        }
                        maske = Some(neu);
                        stream = neuer_stream;
                    }
                    // Auch bei gleicher Maske: Die Live-Fassung folgt dem Klang,
                    // und eine weiterhin fehlende Auswahl bleibt ausdrücklich stumm.
                    match grund {
                        None => state.seq_transfer.live_revision(&id, &revision, neu),
                        Some(grund) => state.seq_transfer.live_stumm(&id, &grund),
                    }
                }
            }
            Err(Ausfall::Quelle(grund))
                if grund == super::LIVE_KLANG_GEWECHSELT
                    || grund == super::LIVE_QUELLE_GEWECHSELT =>
            {
                // Der Live-Stand hat sich beim Lesen bewegt. Der Abgriff bleibt, wie er ist.
                nachholen = true;
            }
            Err(Ausfall::Quelle(grund)) => {
                nachholen = false;
                state.seq_transfer.newer(&id, None);
                state.seq_transfer.quellgrund(&id, &grund);
            }
            Err(Ausfall::Belegt) => nachholen = true,
            Err(Ausfall::Haushalt(grund)) => {
                tracing::debug!(%grund, "Quellwache verschoben");
                nachholen = true;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strom_revision_ist_dieselbe_wie_die_der_ablage() {
        let bytes: Vec<u8> = (0..200_000u32).map(|i| (i * 7 % 251) as u8).collect();
        let mut strom = Strom::neu();
        for stueck in bytes.chunks(PUFFER - 3) {
            strom.weiter(stueck);
        }
        assert_eq!(
            strom.fertig(),
            crate::projekt::ablage::revision_bytes(&bytes)
        );
        assert_eq!(
            Strom::neu().fertig(),
            crate::projekt::ablage::revision_bytes(&[])
        );
    }

    #[test]
    fn eine_meldung_erspart_das_lesen_und_fremde_meldungen_zaehlen_nicht() {
        let m = |n: &str, r: &str| (n.to_string(), r.to_string());
        assert_eq!(projekt_tat("A", &[], false, false), Tat::Nichts);
        assert_eq!(projekt_tat("A", &[m("B", "1")], false, false), Tat::Nichts);
        assert_eq!(
            projekt_tat("A", &[m("A", "1"), m("B", "2"), m("A", "3")], false, true),
            Tat::Revision("3".into())
        );
        assert_eq!(projekt_tat("A", &[m("B", "2")], true, false), Tat::Lesen);
        assert_eq!(projekt_tat("A", &[], false, true), Tat::Lesen);
    }

    #[test]
    fn wachbedarf_ist_nie_projekt_io_und_bleibt_klein() {
        let b = wachbedarf(PUFFER as u64 * 2, true);
        assert_eq!(b.klasse, Jobklasse::Analyse);
        assert!(b.bytes_spitze <= MIB);
        assert!(wachbedarf(u64::MAX, false).bytes_spitze <= 64 * MIB);
        assert_eq!(wachbedarf(0, false).io_einheiten, 0);
    }

    #[test]
    fn nur_ein_wachjob_zugleich() {
        let merker = AtomicBool::new(false);
        let erste = belegen(&merker);
        assert!(erste.is_some());
        assert!(belegen(&merker).is_none());
        drop(erste);
        assert!(belegen(&merker).is_some());
    }
}
