//! `seqRendern`: globaler oder Deck-Sequenzer eines gespeicherten Projekts oder
//! vollständigen Live-Snapshots wird eine Datei.
//!
//! Das Sequenzer-Studio arbeitet auf einem kanonischen Projekt und spielt es über
//! die Ereignisleitung.
//!
//! Länge und Plan. `takte` sind musikalische Takte zu vier Vierteln,
//! `durchlaeufe` die Durchläufe der Folge — in jedem Weg dasselbe. Welcher Weg
//! rechnet, entscheidet nur die Quelle (`projekt`, `seqDeck`), nie ein Pegelfeld.

use std::sync::Arc;

use tracing::info;

use super::arrangement_audio::ArrangementAbsicht;
use super::protocol::{ErrorCode, Event};
use super::state::AppState;
use super::ws::exporte::ExportLauf;
use super::ws::fehler;
use crate::audio::mustervorhoeren::FAHNE_MAX_S;
use crate::muster::{BEAT_RATE, MAX_TAKTE, VORGABE_TAKTE};
use crate::projekt::planung::{
    PatternPreviewPlan, Renderlaenge, Sequenzmass, compile_sequencer_render_laenge,
    compile_sequencer_render_nahtlos, sequenz_ende, sequenz_frames, sequenz_mass,
};
use crate::projekt::{MusicalTime, Project, TrackContent};
use crate::ressourcen::{Bedarf, Jobklasse};

#[path = "seq_render_stream.rs"]
mod streaming;

pub(super) struct RenderWahl {
    pub stems: Option<super::seq_stems::StemWunsch>,
    pub projekt: Option<String>,
    pub deck: Option<crate::deck::DeckId>,
    pub ziel_spitze_dbfs: Option<f32>,
    pub ueberschreiben: bool,
    /// Familienmanifest neben dem Beat — nur auf Wunsch.
    pub familie: bool,
    /// Nur zum Messen: eigener Ordner, nicht in der Bibliothek.
    pub probe: bool,
}

/// Ob dieser Render eine Messung ist. Sagt der Auftrag es selbst, gilt das. Ein Agent mit älterem Adapter kennt das Feld
/// nicht, nennt seine Testdateien aber „zz…“.
pub(super) fn ist_messung(probe: Option<bool>, agent: bool, name: Option<&str>) -> bool {
    probe.unwrap_or_else(|| {
        agent && name.is_some_and(|n| n.trim_start().to_lowercase().starts_with("zz"))
    })
}

/// Wie lang ein Render werden soll — die zwei Längenfelder von `seqRendern` und
/// `seqRenderPlanen`. Fehlen beide, rechnet das Raster [`VORGABE_TAKTE`] Takte und
/// jede andere Quelle einen Durchlauf.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Laengenwunsch {
    /// Musikalische Takte zu vier Vierteln, ab Takt 1.
    pub takte: Option<u32>,
    /// Durchläufe der Folge: die Kette, wenn sie an ist, sonst das spielende
    /// Muster.
    pub durchlaeufe: Option<u32>,
    /// Eine Datei, die in sich schließt: nur ganze Durchläufe, kein Ausklang am Ende.
    pub nahtlos: bool,
}

/// Obergrenzen gegen Unsinn, nicht die wirkliche Grenze: Die ist der Arbeitsraum
/// für Ereignisse, Klänge und Samples, und er wird vorab geprüft. 4096 Takte sind
/// die Grenze der Schnittfläche; zusätzlich gilt beim Dateirender die RIFF-Grenze.
pub(super) const TAKTE_HOECHSTENS: u32 = 4096;
pub(super) const DURCHLAEUFE_HOECHSTENS: u32 = 256;

/// Welcher Weg rechnet: mit einem gespeicherten Projekt oder einem Deck-Sequenzer
/// die Ereignisleitung, sonst das Raster im Spiegel. Nur die Quelle
/// entscheidet.
pub(super) fn ueber_ereignisleitung(
    projekt: Option<&str>,
    deck: Option<crate::deck::DeckId>,
) -> bool {
    projekt.is_some() || deck.is_some()
}

/// Was ein Render rechnen würde — die Antwort auf `seqRenderPlanen` und die Länge,
/// gegen die der Render selbst seinen Arbeitsraum hält.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Renderbericht {
    /// `raster` (der bearbeitete Platz des globalen Live-Sequenzers), `live`
    /// (der Live-Stand eines Deck-Sequenzers) oder `projekt`.
    pub quelle: &'static str,
    /// `platz` (ein Takt des Rasters), `muster` (das spielende Muster) oder
    /// `kette`.
    pub umfang: &'static str,
    pub takte: f64,
    pub durchlaeufe: f64,
    pub takte_je_durchlauf: f64,
    /// Frames des musikalischen Teils bei [`BEAT_RATE`], ohne Ausklang.
    pub frames: u64,
    pub bpm: f64,
    /// Wie lang der Ausklang höchstens dazukommt, in Sekunden.
    pub ausklang_max_s: f64,
    /// Nur Stemexport: Abgriffe je Frame des einen Laufs.
    pub abgriffe: Option<u32>,
    /// Nur Stemexport: geschätzte Rechenzeit am langsamsten Zielrechner.
    pub schaetzung_s: Option<f64>,
}

impl Renderbericht {
    fn dauer_s(&self) -> f64 {
        self.frames as f64 / f64::from(BEAT_RATE)
    }

    /// Die Antwort auf `seqRenderPlanen`.
    pub(super) fn ereignis(&self, id: u32) -> Event {
        Event::SeqRenderPlan {
            id,
            quelle: self.quelle,
            umfang: self.umfang,
            takte: self.takte,
            durchlaeufe: self.durchlaeufe,
            takte_je_durchlauf: self.takte_je_durchlauf,
            frames: self.frames,
            abtastrate: BEAT_RATE,
            dauer_s: self.dauer_s(),
            ausklang_max_s: self.ausklang_max_s,
            bpm: self.bpm,
            abgriffe: self.abgriffe,
            schaetzung_s: self.schaetzung_s,
        }
    }

    /// „160 Takte = 1 Durchlauf der Kette bei 128 BPM, 300,00 s“ — der Kern
    /// jedes Satzes, mit dem ein Render vor dem Rechnen abgelehnt wird.
    fn beschreibung(&self) -> String {
        let umfang = match self.umfang {
            "kette" => "der Kette",
            "platz" => "des bearbeiteten Platzes",
            _ => "des Musters",
        };
        format!(
            "{} {} = {} {} {umfang} bei {} BPM, {} s",
            zahl(self.takte),
            if ist_eins(self.takte) {
                "Takt"
            } else {
                "Takte"
            },
            zahl(self.durchlaeufe),
            if ist_eins(self.durchlaeufe) {
                "Durchlauf"
            } else {
                "Durchläufe"
            },
            zahl(self.bpm),
            komma(self.dauer_s(), 2),
        )
    }
}

fn ist_eins(x: f64) -> bool {
    (x - 1.0).abs() < 1e-9
}

/// Eine Zahl für einen Satz: ganz ohne Nachkommastellen, sonst mit dreien.
fn zahl(x: f64) -> String {
    if (x - x.round()).abs() < 1e-9 {
        format!("{}", x.round() as i64)
    } else {
        komma(x, 3)
    }
}

fn komma(x: f64, stellen: usize) -> String {
    format!("{x:.stellen$}").replace('.', ",")
}

fn mib(bytes: u64) -> f64 {
    bytes as f64 / (1024.0 * 1024.0)
}

/// Die Zielspitze, bevor irgendetwas gelesen oder gerechnet wird — dieselbe
/// Grenze wie [`normalisiere_spitze`].
pub(super) fn pruefe_zielspitze(ziel: Option<f32>) -> Result<(), String> {
    match ziel {
        Some(z) if !z.is_finite() || !(-24.0..=0.0).contains(&z) => {
            Err("Zielspitze muss zwischen -24 und 0 dBFS liegen".into())
        }
        _ => Ok(()),
    }
}

/// Die Takte eines Raster-Renders. Der bearbeitete Platz ist ein Takt, ein
/// Durchlauf also ein Takt; beide Felder zusammen nur, wenn sie dasselbe sagen. Die
/// Grenze [`MAX_TAKTE`] ist technisch: Die Reservierung des Rasterexports ist auf
/// sechzehn Takte bemessen.
pub(super) fn raster_takte(wunsch: Laengenwunsch) -> Result<u32, String> {
    if wunsch.nahtlos {
        return Err(
            "Nahtlos rechnet nur ein gespeichertes Projekt oder ein Deck-Sequenzer, nicht den \
                    bearbeiteten Platz allein. Gerechnet wurde nichts."
                .into(),
        );
    }
    let takte = match (wunsch.takte, wunsch.durchlaeufe) {
        (None, None) => VORGABE_TAKTE,
        (Some(t), None) => t,
        (None, Some(n)) => n,
        (Some(t), Some(n)) if t == n => t,
        (Some(t), Some(n)) => {
            return Err(format!(
                "takte ({t}) und durchlaeufe ({n}) widersprechen sich: Der bearbeitete Platz \
                 ist ein Takt, ein Durchlauf also ein Takt. Nur eines von beiden nennen."
            ));
        }
    };
    if takte == 0 || takte > MAX_TAKTE {
        return Err(format!(
            "Der bearbeitete Platz rechnet 1 bis {MAX_TAKTE} Takte (ein Durchlauf ist ein \
             Takt), nicht {takte}. Länger rechnet ein gespeichertes Projekt oder ein \
             Deck-Sequenzer."
        ));
    }
    Ok(takte)
}

/// Was ohne das Dokument feststeht: ab 1, und gegen Unsinn gedeckelt.
fn pruefe_wunsch(wunsch: Laengenwunsch) -> Result<(), String> {
    if let Some(t) = wunsch.takte
        && !(1..=TAKTE_HOECHSTENS).contains(&t)
    {
        return Err(format!(
            "takte zählt 1 bis {TAKTE_HOECHSTENS} Takte, nicht {t}."
        ));
    }
    if let Some(n) = wunsch.durchlaeufe
        && !(1..=DURCHLAEUFE_HOECHSTENS).contains(&n)
    {
        return Err(format!(
            "durchlaeufe zählt 1 bis {DURCHLAEUFE_HOECHSTENS}, nicht {n}."
        ));
    }
    Ok(())
}

/// „Nahtlos“ gilt der einen Datei; ein Stemsatz hat sein eigenes Ende (`tail`).
fn pruefe_nahtlos(wunsch: Laengenwunsch, stems: bool) -> Result<(), String> {
    if wunsch.nahtlos && stems {
        return Err(
            "Nahtlos gilt der einen Datei, nicht dem Stemsatz. Gerechnet wurde nichts.".into(),
        );
    }
    Ok(())
}

fn pruefe_projekt(projekt: Option<&str>, name: &str) -> Result<(), String> {
    if projekt.is_some_and(|p| !super::projekte::name_erlaubt(p)) {
        return Err(format!("Projektname {name} ist nicht erlaubt"));
    }
    Ok(())
}

/// Die Länge eines Renders aus Projekt oder Live-Stand: Takte ab Takt 1 oder ganze
/// Durchläufe; beide nur, wenn sie dieselbe Länge nennen. Ohne beide ein Durchlauf
/// — die Folge einmal, wie sie gebaut ist.
fn loese_laenge(mass: &Sequenzmass, wunsch: Laengenwunsch) -> Result<Renderlaenge, String> {
    pruefe_wunsch(wunsch)?;
    if mass.durchlauf <= MusicalTime::ZERO {
        return Err("Die Folge des Sequenzers hat keine Länge; gerechnet wird nichts.".into());
    }
    let laenge = match (wunsch.takte, wunsch.durchlaeufe) {
        (None, None) => Renderlaenge::Durchlaeufe(1),
        (None, Some(n)) => Renderlaenge::Durchlaeufe(n),
        (Some(t), None) => Renderlaenge::Takte(t),
        (Some(t), Some(n)) if mass.deckt_sich(t, n) => Renderlaenge::Durchlaeufe(n),
        (Some(t), Some(n)) => {
            let je = mass.takte_je_durchlauf();
            return Err(format!(
                "takte ({t}) und durchlaeufe ({n}) widersprechen sich: Ein Durchlauf der Folge \
                 hat {} Takte; durchlaeufe {n} wären {} Takte. Nur eines von beiden nennen.",
                zahl(je),
                zahl(je * f64::from(n)),
            ));
        }
    };
    // Nahtlos schließt nur, was ganz herumkommt: Takte zählen, wenn sie ganze Durchläufe sind.
    if let Renderlaenge::Takte(t) = laenge
        && wunsch.nahtlos
    {
        let je = mass.takte_je_durchlauf();
        let n = (f64::from(t) / je).round() as u32;
        if n == 0 || !mass.deckt_sich(t, n) {
            return Err(format!(
                "Nahtlos braucht ganze Durchläufe: Ein Durchlauf der Folge hat {} Takte, takte ({t}) \
                 endet mittendrin. Gerechnet wurde nichts.",
                zahl(je),
            ));
        }
        return Ok(Renderlaenge::Durchlaeufe(n));
    }
    Ok(laenge)
}

/// Die Dateigrenze wird vorab geprüft. Die Musikdauer bestimmt keinen
/// PCM-RAM-Vorrat; Vorhörungen haben ihre eigene 64-MiB-Grenze.
fn pruefe_laenge(bericht: &Renderbericht) -> Result<(), String> {
    let frames = bericht
        .frames
        .checked_add(u64::from(BEAT_RATE) * FAHNE_MAX_S)
        .ok_or("Renderlänge überläuft")?;
    crate::schnitt::stream_pcm::pruefe_wav_frames(frames, 32).map_err(|e| {
        format!(
            "Der Render ({}): {e}. Gerechnet wurde nichts.",
            bericht.beschreibung()
        )
    })
}

/// Was der Haushalt einem Auftrag höchstens zugesteht — dieselbe Grenze, die
/// er bei der Zulassung prüft (`Haushalt::bedarf_pruefen`).
fn arbeitsgrenze(state: &AppState) -> u64 {
    let grenzen = state.ressourcen().haushalt().grenzen();
    grenzen.bytes_je_job.min(grenzen.bytes_gesamt)
}

/// Der Arbeitsbedarf gegen die Grenze je Auftrag — vor der Zulassung und mit einem
/// Satz statt der Absage `EinzelauftragZuGross`.
fn pruefe_arbeitsraum(
    bericht: &Renderbericht,
    bedarf: u64,
    grenze: u64,
    mit_samples: bool,
) -> Result<(), String> {
    if bedarf <= grenze {
        return Ok(());
    }
    Err(format!(
        "Der Render ({}) bräuchte {} MiB Arbeitsspeicher{}; je Auftrag erlaubt sind {} MiB. \
         Gerechnet wurde nichts — weniger Takte oder Durchläufe wählen.",
        bericht.beschreibung(),
        komma(mib(bedarf), 1),
        if mit_samples { " samt Samples" } else { "" },
        komma(mib(grenze), 1),
    ))
}

/// Der Plan eines Raster-Renders: der bearbeitete Platz des globalen
/// Live-Sequenzers, ein Takt je Durchlauf, ohne Kette.
fn plane_raster(state: &AppState, wunsch: Laengenwunsch) -> Result<Renderbericht, String> {
    let takte = raster_takte(wunsch)?;
    let auftrag = crate::muster::auftrag_aus(state, takte)?;
    plane_raster_auftrag(state, &auftrag)
}

/// Dieselbe verständliche Speicherabsage beim Plan und beim direkten Render;
/// nach dem Sampleladen wird der tatsächliche Auftrag erneut geprüft.
pub(super) fn plane_raster_auftrag(
    state: &AppState,
    auftrag: &crate::muster::Klangauftrag,
) -> Result<Renderbericht, String> {
    let takte = auftrag.takte;
    let bericht = Renderbericht {
        quelle: "raster",
        umfang: "platz",
        takte: f64::from(takte),
        durchlaeufe: f64::from(takte),
        takte_je_durchlauf: 1.0,
        frames: crate::muster::raster_frames(auftrag.bpm, takte),
        bpm: auftrag.bpm,
        ausklang_max_s: crate::muster::AUSKLANG_MAX_S,
        abgriffe: None,
        schaetzung_s: None,
    };
    pruefe_arbeitsraum(
        &bericht,
        crate::muster::render_bytes_spitze(auftrag),
        arbeitsgrenze(state),
        true,
    )?;
    Ok(bericht)
}

/// Der Plan eines Renders aus einem gelesenen Dokument — gespeichertes Projekt oder
/// Live-Snapshot eines Decks: die Länge auflösen, sie vor dem Übersetzen gegen den
/// Arbeitsraum halten, übersetzen und den Bedarf ohne Samples prüfen. Gerechnet
/// wird nichts. Zurück kommen der übersetzte Plan, der Bericht und der
/// Arbeitsbedarf ohne Samples.
fn plane_dokument(
    dokument: &Project,
    deck: Option<crate::deck::DeckId>,
    wunsch: Laengenwunsch,
    quelle: &'static str,
    name: &str,
    grenze: u64,
) -> Result<(PatternPreviewPlan, Renderbericht, u64), String> {
    let adresse = deck.map(|d| d.index() as u8);
    let mass = sequenz_mass(dokument, adresse).map_err(|e| format!("{name}: {e}"))?;
    let laenge = loese_laenge(&mass, wunsch)?;
    let ende = sequenz_ende(&mass, laenge).map_err(|e| format!("{name}: {e}"))?;
    let je = mass.takte_je_durchlauf();
    let (takte, durchlaeufe) = match laenge {
        Renderlaenge::Durchlaeufe(n) => (je * f64::from(n), f64::from(n)),
        Renderlaenge::Takte(t) => (f64::from(t), f64::from(t) / je),
    };
    let mut bericht = Renderbericht {
        quelle,
        umfang: if mass.kette { "kette" } else { "muster" },
        takte,
        durchlaeufe,
        takte_je_durchlauf: je,
        frames: sequenz_frames(&mass, ende, BEAT_RATE).map_err(|e| format!("{name}: {e}"))?,
        bpm: mass.tempo_bpm,
        ausklang_max_s: if wunsch.nahtlos {
            0.0
        } else {
            FAHNE_MAX_S as f64
        },
        abgriffe: None,
        schaetzung_s: None,
    };
    // Erst die Länge, dann das Übersetzen: Ein zu langer Wunsch legt keine
    // Ereignisse an, bevor er abgelehnt wird.
    pruefe_laenge(&bericht)?;
    let plan = match laenge {
        Renderlaenge::Durchlaeufe(n) if wunsch.nahtlos => {
            compile_sequencer_render_nahtlos(dokument, adresse, n, BEAT_RATE)
        }
        _ => compile_sequencer_render_laenge(dokument, adresse, laenge, BEAT_RATE),
    }
    .map_err(|e| format!("{name}: {e}"))?;
    // Eine stille Datei wäre eine stille Lüge über das, was man gebaut hat.
    if plan.timeline.event_count() == 0 {
        return Err(format!(
            "{name}: im spielenden Muster steht keine Note — es gäbe nur Stille zu schreiben"
        ));
    }
    // Dieselbe Uhr, also dieselbe Zahl — und doch gilt, was übersetzt ist.
    bericht.frames = plan.frames;
    pruefe_laenge(&bericht)?;
    let bedarf = crate::audio::mustervorhoeren::arbeitsbytes_stream(&plan)?;
    pruefe_arbeitsraum(&bericht, bedarf, grenze, false)?;
    Ok((plan, bericht, bedarf))
}

/// Liest, was gerechnet wird: das gespeicherte Projekt oder den Live-Stand
/// der Adresse. Datei-I/O — unter dem Haushalt, nicht auf dem
/// Verbindungs-Task (derselbe Bedarf wie beim Vorhören eines Musters).
async fn lies_dokument(
    state: &Arc<AppState>,
    projektname: Option<String>,
    deck: Option<crate::deck::DeckId>,
) -> Result<(Project, Option<String>), String> {
    let zustand = Arc::clone(state);
    state
        .ressourcen()
        .ausfuehren(
            Bedarf {
                klasse: Jobklasse::ProjektIo,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: 192 * 1024 * 1024,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| {
                if schein.soll_abbrechen() {
                    return Err("Render abgebrochen".to_string());
                }
                match projektname {
                    Some(projektname) => {
                        let stand = super::projekte::lies_kanonisch_in(
                            &super::projekte::ordner(),
                            &projektname,
                        )?
                        .ok_or_else(|| format!("Projekt {projektname} gibt es nicht"))?;
                        Ok((stand.projekt, Some(stand.revision)))
                    }
                    None => super::seq_projekt::projekt_aus_spiegel(
                        &zustand,
                        deck.map_or(
                            crate::commands::Seqadresse::Global,
                            crate::commands::Seqadresse::Deck,
                        ),
                        "Live-Sequenzer",
                        "offline-snapshot",
                    )
                    .map(|p| (p, None)),
                }
            },
        )
        .await
        .map_err(|e| e.to_string())
}

/// Antwort auf `seqRenderPlanen`: was `seqRendern` mit denselben Feldern rechnen
/// würde — Quelle, Umfang, Takte, Durchläufe, Frames und Sekunden — oder der Satz,
/// mit dem es abgelehnt würde. Liest wie der Render das Projekt oder den
/// Live-Stand; geladen, gerechnet und geschrieben wird nichts, und es entsteht kein
/// Export.
pub(super) async fn plane(
    state: &Arc<AppState>,
    id: u32,
    projekt: Option<String>,
    deck: Option<crate::deck::DeckId>,
    wunsch: Laengenwunsch,
    stems: Option<super::seq_stems::StemWunsch>,
) -> Event {
    if stems.is_none() && !ueber_ereignisleitung(projekt.as_deref(), deck) {
        return match plane_raster(state, wunsch) {
            Ok(bericht) => bericht.ereignis(id),
            Err(satz) => fehler(id, ErrorCode::BadRequest, satz),
        };
    }
    let name = projekt.clone().unwrap_or_else(|| "Live-Sequenzer".into());
    if let Err(satz) = pruefe_projekt(projekt.as_deref(), &name)
        .and_then(|()| pruefe_wunsch(wunsch))
        .and_then(|()| pruefe_nahtlos(wunsch, stems.is_some()))
    {
        return fehler(id, ErrorCode::BadRequest, satz);
    }
    let quelle = if projekt.is_some() { "projekt" } else { "live" };
    let dokument = match lies_dokument(state, projekt, deck).await {
        Ok((p, _)) => p,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    match plane_dokument(&dokument, deck, wunsch, quelle, &name, arbeitsgrenze(state)) {
        Ok((plan, mut bericht, _)) => {
            if let Some(stems) = stems {
                if stems
                    .erwartete_revision
                    .is_some_and(|r| r != dokument.edit_revision)
                {
                    return fehler(
                        id,
                        ErrorCode::BadRequest,
                        "Projekt wurde vor dem Stemexport geändert; Stand neu lesen".into(),
                    );
                }
                let bytes = match stems.arbeitsbytes(&plan) {
                    Ok(bytes) => bytes,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                };
                if let Err(e) = pruefe_arbeitsraum(&bericht, bytes, arbeitsgrenze(state), false) {
                    return fehler(id, ErrorCode::BadRequest, e);
                }
                let tail = match stems.tail.frames(BEAT_RATE) {
                    Ok(frames) => frames,
                    Err(e) => return fehler(id, ErrorCode::BadRequest, e),
                };
                bericht.ausklang_max_s = tail as f64 / f64::from(BEAT_RATE);
                // Die Dauer hängt an Frames × Abgriffen: vorab genannt, damit Oberfläche und
                // Adapter ihre Frist danach setzen können.
                let abgriffe = stems.abgriffe(&plan, &dokument);
                bericht.abgriffe = Some(abgriffe);
                bericht.schaetzung_s = Some(super::seq_stems::schaetzung_s(
                    plan.frames + tail as u64,
                    plan.tracks.len(),
                    abgriffe,
                ));
            }
            bericht.ereignis(id)
        }
        Err(satz) => fehler(id, ErrorCode::BadRequest, satz),
    }
}

/// Rechnet den adressierten Sequenzer zu einer WAV.
///
/// Die Länge kommt aus [`Laengenwunsch`]: `takte` sind Takte, `durchlaeufe`
/// Durchläufe der Folge; fehlen beide, ist es ein Durchlauf.
pub(super) async fn rendere_projekt(
    state: &Arc<AppState>,
    id: u32,
    wahl: RenderWahl,
    name: Option<String>,
    wunsch: Laengenwunsch,
    lauf: ExportLauf,
) -> Event {
    let antwort = arbeit(state, id, wahl, name, wunsch, &lauf).await;
    lauf.melde_ergebnis(&antwort);
    antwort
}

async fn arbeit(
    state: &Arc<AppState>,
    id: u32,
    wahl: RenderWahl,
    name: Option<String>,
    wunsch: Laengenwunsch,
    lauf: &ExportLauf,
) -> Event {
    let projekt = wahl
        .projekt
        .clone()
        .unwrap_or_else(|| "Live-Sequenzer".into());
    if let Err(satz) = pruefe_zielspitze(wahl.ziel_spitze_dbfs)
        .and_then(|()| pruefe_wunsch(wunsch))
        .and_then(|()| pruefe_nahtlos(wunsch, wahl.stems.is_some()))
        .and_then(|()| pruefe_projekt(wahl.projekt.as_deref(), &projekt))
    {
        return fehler(id, ErrorCode::BadRequest, satz);
    }

    lauf.fortschritt(0.05);
    let deck = wahl.deck;
    let quelle = if wahl.projekt.is_some() {
        "projekt"
    } else {
        "live"
    };
    let (dokument, revision) = match lies_dokument(state, wahl.projekt.clone(), deck).await {
        Ok(p) => p,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    // Länge, Übersetzung und Arbeitsraum ohne Samples.
    let grenze = arbeitsgrenze(state);
    let (plan, bericht, render_bytes) =
        match plane_dokument(&dokument, deck, wunsch, quelle, &projekt, grenze) {
            Ok(geplant) => geplant,
            Err(satz) => return fehler(id, ErrorCode::BadRequest, satz),
        };
    let bpm = plan.tempo_bpm;
    let render_bytes = if let Some(stems) = &wahl.stems {
        if stems
            .erwartete_revision
            .is_some_and(|r| r != dokument.edit_revision)
        {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Projekt wurde vor dem Stemexport geändert; Stand neu lesen".into(),
            );
        }
        if wahl.ziel_spitze_dbfs.is_some() {
            return fehler(
                id,
                ErrorCode::BadRequest,
                "Stems behalten gemeinsame Pegel; zielSpitzeDbfs weglassen".into(),
            );
        }
        match stems.arbeitsbytes(&plan) {
            Ok(bytes) => bytes,
            Err(e) => return fehler(id, ErrorCode::BadRequest, e),
        }
    } else {
        render_bytes
    };
    let herkunft = match revision
        .as_deref()
        .map(|revision| {
            let mass = sequenz_mass(&dokument, deck.map(|d| d.index() as u8))
                .map_err(|e| e.to_string())?;
            let ende =
                sequenz_ende(&mass, loese_laenge(&mass, wunsch)?).map_err(|e| e.to_string())?;
            super::seq_herkunft::erstellen(
                &dokument,
                &projekt,
                revision,
                deck.map(|d| d.index() as u8),
                ende,
            )
        })
        .transpose()
    {
        Ok(h) => h,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    lauf.fortschritt(0.15);

    // Clips auf den Stimmen kommen als gehaltene Leihen des Haushalts — wie
    // beim Vorhören und beim Arrangement, nicht als zweite Kopie.
    let abbruch_lauf = lauf.clone();
    let absicht = ArrangementAbsicht {
        klasse: Jobklasse::Export,
        bereich: format!("seq-render-{}", lauf.export_id()),
        generation: lauf.export_id(),
        rate: BEAT_RATE,
        quell_bereich: None,
        abbruch: Arc::new(move || abbruch_lauf.soll_abbrechen()),
    };
    let mut samples = Vec::new();
    for (index, track) in plan.tracks.iter().enumerate() {
        if matches!(&track.content, TrackContent::Instrument { instrument } if instrument.sample_source_id.is_some())
        {
            match super::mustervorhoeren::sample_mit_absicht(
                state, &dokument, track, &absicht, index,
            )
            .await
            {
                Ok(leihe) => samples.push((track.id.clone(), leihe)),
                Err(e) => return fehler(id, ErrorCode::LadeFehler, e),
            }
        }
    }
    let bytes_spitze = match super::sampler_worker::arbeitsbytes(&samples, BEAT_RATE, render_bytes)
    {
        Ok(n) => n,
        Err(e) => return fehler(id, ErrorCode::LadeFehler, e),
    };
    // Mit den Samples noch einmal gegen die Grenze je Auftrag — ein Satz statt der
    // Absage des Haushalts, und noch immer vor dem Rechnen.
    if let Err(satz) = pruefe_arbeitsraum(&bericht, bytes_spitze, grenze, true) {
        return fehler(id, ErrorCode::BadRequest, satz);
    }

    let arbeits_lauf = lauf.clone();
    let ziel_spitze = wahl.ziel_spitze_dbfs;
    let ueberschreiben = wahl.ueberschreiben;
    let familie = wahl.familie;
    let probe = wahl.probe;
    // Projekt und Revision für die musikalische Fassung einer Familie — nur bei einem
    // gespeicherten Projekt; ein Live-Stand hat keine Revision.
    let kontext =
        revision.as_ref().map(
            |revision| crate::ressourcen::renderherkunft::Renderkontext {
                projekt: projekt.clone(),
                revision: revision.clone(),
                edit_revision: dokument.edit_revision,
                spur_id: None,
                datei: None,
            },
        );
    let ergebnis = state
        .ressourcen()
        .ausfuehren(
            Bedarf {
                klasse: Jobklasse::Export,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| {
                let ordner = crate::muster::render_ordner(probe);
                let seit = std::time::SystemTime::now();
                let mut abbruch = || schein.soll_abbrechen() || arbeits_lauf.soll_abbrechen();
                // Die Closure hält die Leihen bis hinter den letzten Samplezugriff.
                let stereo = super::sampler_worker::vorbereiten(&samples, BEAT_RATE, &mut abbruch)?;
                arbeits_lauf.fortschritt(0.3);
                if let Some(mut stems) = wahl.stems {
                    // `familie` am Befehl gilt auch für den Stemsatz.
                    stems.familie |= familie;
                    drop(plan);
                    let mass = sequenz_mass(&dokument, deck.map(|d| d.index() as u8))
                        .map_err(|e| e.to_string())?;
                    let laenge = loese_laenge(&mass, wunsch)?;
                    let stem_name = crate::muster::beat_name_in(name.as_deref(), &ordner);
                    // Ein Lauf, viele Abgriffe; der Fortschritt zählt Frames, damit eine Frist am
                    // Fortschritt hängen kann statt an einer festen Zeit.
                    let g = super::seq_stems::exportiere(
                        &ordner,
                        &dokument,
                        deck.map(|d| d.index() as u8),
                        laenge,
                        &stems,
                        &stereo,
                        &stem_name,
                        ueberschreiben,
                        kontext,
                        &mut abbruch,
                        &mut |f, frames, gesamt| arbeits_lauf.fortschritt_frames(f, frames, gesamt),
                        &mut |e| arbeits_lauf.melde_bereinigungsfehler(e),
                    )?;
                    let dateiname = g
                        .pfad
                        .file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .into_owned();
                    if probe {
                        crate::muster::begrenze_proben(seit);
                    }
                    return Ok((
                        crate::muster::Gerendert {
                            pfad: g.pfad,
                            name: dateiname,
                            frames: (g.dauer_s * f64::from(BEAT_RATE)).round() as u64,
                            dauer_s: g.dauer_s,
                            spitze: g.spitze,
                            bpm,
                            endpruefung: g.pruefung,
                            familie: g.familie,
                        },
                        Some(g.manifest),
                    ));
                }
                streaming::rechne_und_schreibe_in(
                    &ordner,
                    plan,
                    &stereo,
                    name.as_deref(),
                    ziel_spitze,
                    ueberschreiben,
                    familie.then_some(streaming::Familienwunsch { kontext }),
                    &arbeits_lauf,
                    &mut abbruch,
                    herkunft.as_ref(),
                )
                .map(|g| {
                    if probe {
                        crate::muster::begrenze_proben(seit);
                    }
                    (g, None)
                })
            },
        )
        .await;

    match ergebnis {
        Ok((g, stems)) => {
            // Der vereinheitlichte Pfad ist die Kennung in der Bibliothek —
            // dieselbe Form wie beim Raster-Beat (`rendere_muster_arbeit`).
            let pfad = crate::bibliothek::vereinheitliche(&g.pfad);
            info!(
                projekt = %projekt,
                pfad = %pfad,
                frames = g.frames,
                dauer_s = g.dauer_s,
                spitze = g.spitze,
                bpm = g.bpm,
                takte = bericht.takte,
                durchlaeufe = bericht.durchlaeufe,
                umfang = bericht.umfang,
                "Sequenzerprojekt gerendert"
            );
            if !probe {
                super::ws::trage_render_ein(state, &g.pfad, g.bpm, "Beat").await;
            }
            if let Some(manifest) = stems.as_ref().filter(|_| !probe)
                && let Some(files) = manifest["dateien"].as_array()
            {
                for file in files {
                    if let Some(path) = file["pfad"].as_str() {
                        super::ws::trage_render_ein(
                            state,
                            std::path::Path::new(path),
                            g.bpm,
                            "Stem",
                        )
                        .await;
                    }
                }
            }
            Event::SeqGerendert {
                id,
                stems,
                pfad,
                name: g.name,
                dauer_s: g.dauer_s,
                spitze: g.spitze,
                bpm: g.bpm,
                // Geprüft vor der Veröffentlichung; Familie nur auf Wunsch.
                endpruefung: g.endpruefung,
                familie: g.familie.map(|p| p.to_string_lossy().into_owned()),
                // Der Beleg für „Zum Deckplan“: derselbe Bericht, gegen den der Render seinen
                // Arbeitsraum gehalten hat.
                umfang: Some(super::protocol::RenderUmfang {
                    musik_frames: bericht.frames,
                    abtastrate: BEAT_RATE,
                    takte: bericht.takte,
                }),
            }
        }
        Err(e) => fehler(
            id,
            ErrorCode::LadeFehler,
            format!("Beat nicht gerendert: {e}"),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Stimme;
    use crate::commands::Seqadresse;
    use crate::muster::normalisiere_spitze;
    use crate::projekt::planung::{
        BlockPlanner, CallbackEventKind, CallbackPayload, compile_project,
        compile_sequencer_render, compile_sequencer_render_at,
    };
    use crate::projekt::{ObjectId, TempoMap};

    /// Ein Sechzehntel bei 120 BPM und 48 kHz.
    const SCHRITT_FRAMES: u64 = 6_000;
    /// Ein Takt bei 120 BPM und 48 kHz.
    const TAKT_FRAMES: u64 = 96_000;

    /// Wessen Datei bleibt: Was die Oberfläche rechnet, bleibt unter jedem Namen; ein Agent mit älterem Adapter sagt mit „zz…“,
    /// dass er nur misst; und wer das Feld nennt, bekommt genau das.
    #[test]
    fn eine_messung_ist_was_der_auftrag_oder_der_name_eines_agenten_sagt() {
        for (probe, agent, name, soll) in [
            (None, false, Some("zz-mein-stueck"), false),
            (None, false, None, false),
            (None, true, Some("zz-acht1"), true),
            (None, true, Some(" ZZ Ref Race"), true),
            (None, true, Some("Nachtfahrt"), false),
            (None, true, None, false),
            (Some(false), true, Some("zz-behalten"), false),
            (Some(true), false, Some("Nachtfahrt"), true),
        ] {
            assert_eq!(
                ist_messung(probe, agent, name),
                soll,
                "{probe:?} {agent} {name:?}"
            );
        }
    }

    #[test]
    fn explizite_zielspitze_skaliert_pcm_und_ohne_option_bleibt_es_bitgleich() {
        let original = [0.01f32, -0.125, 0.25, -0.05, 0.0];
        let mut ohne = original;
        assert_eq!(
            normalisiere_spitze(&mut ohne, None, &mut || false).unwrap(),
            0.25
        );
        assert_eq!(ohne, original);
        let mut laut = original;
        let peak = normalisiere_spitze(&mut laut, Some(-3.0), &mut || false).unwrap();
        let ziel = crate::audio::dsp::db_zu_linear(-3.0);
        assert!((peak - ziel).abs() < 1e-6);
        assert_eq!(laut[2], ziel);
        assert!(
            (laut[1] / laut[2] + 0.5).abs() < 1e-6,
            "Dynamik und Polarität bleiben"
        );
        assert_ne!(laut, original, "Kontrolle muss anderen Pegel finden");
        assert!(normalisiere_spitze(&mut laut, Some(0.01), &mut || false).is_err());
        assert!(normalisiere_spitze(&mut laut, Some(-3.0), &mut || true).is_err());
        assert_eq!(
            normalisiere_spitze(&mut [0.0; 4], Some(-1.0), &mut || false).unwrap(),
            0.0
        );
    }

    #[test]
    fn deck_render_rechnet_die_eigene_kette_statt_des_globalen_musters() {
        use crate::deck::DeckId;
        use crate::projekt::PatternRepeat;
        let state = AppState::mit_audio("127.0.0.1:7826", None, None, true).unwrap();
        state.setze_deck_inhalt(DeckId::B, super::super::protocol::Deckinhalt::Sequenzer);
        let spiegel = state.seq(Seqadresse::Deck(DeckId::B));
        spiegel.setze_seq_bpm(120.0);
        spiegel.setze_seq_schritt(Stimme::Kick, 0, true);
        spiegel.setze_seq_platz(1);
        spiegel.setze_seq_schritt(Stimme::Snare, 4, true);
        let mut p = super::super::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Deck(DeckId::B),
            "Deck B",
            "deck-b-render",
        )
        .unwrap();
        assert!(p.global_sequencer.is_none());
        let seq = p
            .decks
            .iter_mut()
            .find(|d| d.address == 1)
            .unwrap()
            .sequencer
            .as_mut()
            .unwrap();
        seq.chain_enabled = true;
        seq.chain = vec![
            PatternRepeat::new(seq.pattern_ids[0].clone(), 1),
            PatternRepeat::new(seq.pattern_ids[1].clone(), 2),
        ];
        let plan = compile_sequencer_render_at(&p, Some(1), 2, BEAT_RATE).unwrap();
        assert_eq!(plan.frames, 6 * TAKT_FRAMES);
        let framezahl = plan.frames;
        let angriffe = einsaetze(BlockPlanner::new(plan.timeline).unwrap(), framezahl);
        assert_eq!(angriffe.len(), 6);
        assert!(angriffe[0] <= 1);
        assert!(angriffe[1].abs_diff(TAKT_FRAMES + 4 * SCHRITT_FRAMES) <= 1);
        assert!(compile_sequencer_render_at(&p, Some(0), 2, BEAT_RATE).is_err());
        assert!(compile_sequencer_render(&p, 2, BEAT_RATE).is_err());

        // Ein Durchlauf hat hier drei Takte (A einmal, B zweimal).
        let mass = sequenz_mass(&p, Some(1)).unwrap();
        assert!(mass.kette);
        assert!((mass.takte_je_durchlauf() - 3.0).abs() < 1e-12);
        assert!(mass.deckt_sich(6, 2));
        assert!(
            !mass.deckt_sich(4, 1),
            "Kontrolle: vier Takte sind kein Durchlauf"
        );
        let sechs = compile_sequencer_render_laenge(&p, Some(1), Renderlaenge::Takte(6), BEAT_RATE)
            .unwrap();
        assert_eq!(
            sechs.frames,
            6 * TAKT_FRAMES,
            "sechs Takte sind zwei Durchläufe"
        );
        let sechs_frames = sechs.frames;
        assert_eq!(
            einsaetze(BlockPlanner::new(sechs.timeline).unwrap(), sechs_frames),
            angriffe,
            "ganze Durchläufe, als Takte gezählt: dieselben Anschläge"
        );
        let zwei = compile_sequencer_render_laenge(&p, Some(1), Renderlaenge::Takte(2), BEAT_RATE)
            .unwrap();
        assert_eq!(
            zwei.frames,
            2 * TAKT_FRAMES,
            "zwei Takte enden mitten in der Kette, nicht nach ihr"
        );
        let zwei_frames = zwei.frames;
        assert_eq!(
            einsaetze(BlockPlanner::new(zwei.timeline).unwrap(), zwei_frames),
            angriffe[..2].to_vec(),
            "die ersten zwei Takte: die Kick in A und die Snare im ersten B"
        );
    }

    /// Ein Projekt, wie das Studio es anlegt (`seq_projekt::projekt_aus_spiegel`),
    /// mit genau den genannten Sechzehnteln auf einer Spur, bei 120 BPM.
    fn studio_projekt(schritte: &[i64]) -> Project {
        let state = AppState::mit_audio("127.0.0.1:7826", None, None, true).expect("Testzustand");
        // Ein Schritt muss stehen, damit das Muster eine Note als Vorlage trägt.
        state
            .seq(Seqadresse::Global)
            .setze_seq_schritt(Stimme::Kick, 2, true);
        let mut p = super::super::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Global,
            "Render",
            "render-test",
        )
        .expect("Projekt aus dem Spiegel");
        p.tempo = TempoMap::constant(120.0);
        let seq = p.global_sequencer.as_mut().expect("globaler Sequenzer");
        seq.state.tempo_bpm = 120.0;
        seq.state.chain_enabled = false;
        let spielend = seq.state.playing_pattern_id.clone();
        let muster = p
            .patterns
            .iter_mut()
            .find(|m| m.id == spielend)
            .expect("spielendes Muster");
        let vorlage = muster
            .notes
            .iter()
            .find(|n| n.start.tick == 480)
            .expect("die gesetzte Note auf Schritt 3")
            .clone();
        muster.notes = schritte
            .iter()
            .map(|&schritt| {
                let mut note = vorlage.clone();
                note.id = ObjectId(format!("render-note-{schritt}"));
                note.start = MusicalTime::ticks(schritt * 240);
                note.original_start = Some(note.start);
                note
            })
            .collect();
        p.validate().expect("gültiges Projekt");
        p
    }

    /// Die Frames aller Anschläge, die ein Planer in `frames` Frames ausgibt.
    fn einsaetze(mut planer: BlockPlanner, frames: u64) -> Vec<u64> {
        let mut payload = CallbackPayload::with_capacity(4096);
        let mut liste = Vec::new();
        let mut von = 0u64;
        while von < frames {
            let n = 480.min(frames - von) as u32;
            planer.plan_block(von, n, &mut payload).expect("Block");
            for ereignis in payload.events() {
                if matches!(
                    ereignis.kind,
                    CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                ) {
                    liste.push(von + u64::from(ereignis.sample_offset));
                }
            }
            von += u64::from(n);
        }
        liste
    }

    fn spitze(pcm: &[f32], von: usize, bis: usize) -> f32 {
        let ende = (bis * 2).min(pcm.len());
        pcm[(von * 2).min(ende)..ende]
            .iter()
            .fold(0.0f32, |hoechste, wert| hoechste.max(wert.abs()))
    }

    fn sample_project(deck: Option<crate::deck::DeckId>, pitch: f32) -> (Project, ObjectId) {
        use crate::projekt::{Source, SourceOrigin};
        let state = AppState::mit_audio("127.0.0.1:7826", None, None, true).unwrap();
        let address = deck.map_or(Seqadresse::Global, Seqadresse::Deck);
        if let Some(deck) = deck {
            state.setze_deck_inhalt(deck, super::super::protocol::Deckinhalt::Sequenzer);
        }
        state.seq(address).setze_seq_bpm(120.0);
        state.seq(address).setze_seq_schritt(Stimme::Kick, 0, true);
        state.seq(address).setze_seq_note(Stimme::Kick, 0, 36);
        state.spiegle_seq_mischung(address, |m| m.seq_clip_tonhoehe[0] = pitch);
        let mut project =
            super::super::seq_projekt::projekt_aus_spiegel(&state, address, "Sample", "render")
                .unwrap();
        project.tempo = TempoMap::constant(120.0);
        let source = ObjectId("samplequelle".into());
        project.sources.push(Source {
            id: source.clone(),
            name: "Testsample".into(),
            location: "nur-im-speicher.wav".into(),
            previous_locations: vec![],
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Imported,
        });
        let track = &mut project.tracks[0];
        let TrackContent::Instrument { instrument } = &mut track.content else {
            panic!("Instrument")
        };
        assert_eq!(
            instrument.parameters["sampleTonhoehe"],
            serde_json::json!(pitch)
        );
        instrument.sample_source_id = Some(source);
        instrument.root_note = 36;
        let track_id = track.id.clone();
        project.validate().unwrap();
        (project, track_id)
    }

    fn sample_pcm(frames: usize) -> crate::decode::GeteilterTrack {
        let pcm = (0..frames)
            .flat_map(|frame| {
                let sample =
                    (std::f32::consts::TAU * 220.0 * frame as f32 / BEAT_RATE as f32).sin() * 0.2;
                [sample, sample]
            })
            .collect::<Vec<_>>();
        Arc::new(crate::decode::TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            2,
            BEAT_RATE,
            frames,
        ))
    }

    #[test]
    fn sample_tuning_survives_project_file_and_reaches_global_and_deck_render() {
        for deck in [None, Some(crate::deck::DeckId::B)] {
            for pitch in [-3.25_f32, 12.5] {
                let (project, track) = sample_project(deck, pitch);
                // Derselbe kanonische Decoder wie beim Lesen einer Projektdatei.
                let mut project = crate::projekt::migration::decode(
                    &serde_json::to_string(&project).unwrap(),
                    "gespeichert",
                )
                .unwrap();
                let samples = [(track, sample_pcm(4_800))];
                let render = |project: &Project| {
                    let plan = compile_sequencer_render_at(
                        project,
                        deck.map(|d| d.index() as u8),
                        1,
                        BEAT_RATE,
                    )
                    .unwrap();
                    crate::audio::mustervorhoeren::rendere_roh(plan, &samples, &mut || false)
                        .unwrap()
                };
                let tuned = render(&project);
                let TrackContent::Instrument { instrument } = &mut project.tracks[0].content else {
                    panic!("Instrument")
                };
                assert_eq!(
                    instrument.parameters["sampleTonhoehe"],
                    serde_json::json!(pitch)
                );
                instrument.parameters.remove("sampleTonhoehe");
                let original = render(&project);
                let active_frames = |pcm: &[f32]| {
                    pcm.as_chunks::<2>()
                        .0
                        .iter()
                        .filter(|f| f[0].abs() > 0.005)
                        .count()
                };
                let base = active_frames(&original);
                let tuned = active_frames(&tuned);
                assert!(base > 4_000, "Kontrolle muss wirklich das Sample spielen");
                if pitch > 0.0 {
                    assert!(
                        tuned < base * 3 / 4,
                        "Hoeher gestimmtes Sample wird kuerzer"
                    );
                } else {
                    assert!(
                        tuned > base * 11 / 10,
                        "Tiefer gestimmtes Sample wird laenger"
                    );
                }
            }
        }
    }

    #[test]
    fn gate_releases_sample_while_one_shot_ignores_note_duration() {
        use crate::projekt::NoteMode;
        let (mut project, track) = sample_project(None, 0.0);
        let pattern = project
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let samples = [(track, sample_pcm(24_000))];
        for (mode, continues) in [(NoteMode::OneShot, true), (NoteMode::Gate, false)] {
            let note = &mut project
                .patterns
                .iter_mut()
                .find(|m| m.id == pattern)
                .unwrap()
                .notes[0];
            note.mode = mode;
            note.duration = MusicalTime::ticks(240);
            let plan = compile_sequencer_render(&project, 1, BEAT_RATE).unwrap();
            let pcm =
                crate::audio::mustervorhoeren::rendere_roh(plan, &samples, &mut || false).unwrap();
            assert!(
                spitze(&pcm, 1_000, 2_000) > 0.01,
                "Sample muss vor Note-Off klingen"
            );
            assert_eq!(spitze(&pcm, 12_000, 20_000) > 0.01, continues);
        }
    }

    /// Der Melder für einen abgeschnittenen Ausklang: Am Ende klingt es noch.
    fn endet_im_ton(pcm: &[f32]) -> bool {
        let frames = pcm.len() / 2;
        spitze(pcm, frames.saturating_sub(480), frames) >= 0.01
    }

    /// Der Renderplan hat Einsatz für Einsatz die Anschläge des
    /// Echtzeitplans — und genau dessen Länge mal die Zahl der Durchläufe.
    #[test]
    fn der_renderplan_hat_die_einsaetze_und_die_laenge_des_echtzeitplans() {
        let mut p = studio_projekt(&[2, 6, 15]);
        // Der Echtzeitweg schaltet den Transport ein (`seq_klangladen::setze_transport`).
        p.global_sequencer.as_mut().unwrap().state.playing = true;
        let echtzeit = compile_project(&p, BEAT_RATE)
            .expect("Echtzeitplan")
            .global_sequencer
            .expect("Zeitlinie des globalen Sequenzers");
        let render = compile_sequencer_render(&p, 2, BEAT_RATE).expect("Renderplan");
        assert_eq!(
            render.frames,
            2 * TAKT_FRAMES,
            "zwei Durchläufe eines Taktes"
        );

        let live = einsaetze(BlockPlanner::new(echtzeit).expect("Planer"), render.frames);
        let offline = einsaetze(
            BlockPlanner::new(render.timeline).expect("Planer"),
            2 * TAKT_FRAMES,
        );
        assert_eq!(live.len(), 6, "drei Noten in zwei Durchläufen: {live:?}");
        assert_eq!(offline, live, "dieselben Anschläge auf denselben Frames");
        for (ist, schritt) in live.iter().zip([2u64, 6, 15, 18, 22, 31]) {
            assert!(
                ist.abs_diff(schritt * SCHRITT_FRAMES) <= 1,
                "Anschlag bei {ist}, erwartet {}",
                schritt * SCHRITT_FRAMES
            );
        }

        // Kontrolle: Der Vergleich findet ein anderes Muster.
        let anders = compile_sequencer_render(&studio_projekt(&[2, 6, 14]), 2, BEAT_RATE)
            .expect("Renderplan");
        assert_ne!(
            einsaetze(
                BlockPlanner::new(anders.timeline).expect("Planer"),
                2 * TAKT_FRAMES
            ),
            live,
            "ein verschobener Schlag muss auffallen"
        );
    }

    /// Das gerechnete PCM klingt an den Anschlägen, ist davor still, so lang
    /// wie die Durchläufe — und der letzte Schlag klingt aus.
    #[test]
    fn das_gerechnete_pcm_klingt_an_den_einsaetzen_und_klingt_aus() {
        let plan =
            compile_sequencer_render(&studio_projekt(&[2, 6, 15]), 2, BEAT_RATE).expect("Plan");
        let frames = plan.frames as usize;
        let pcm = crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false)
            .expect("gerechnetes PCM");
        let laenge = pcm.len() / 2;

        assert!(
            spitze(&pcm, 0, 2 * SCHRITT_FRAMES as usize - 16) < 1e-4,
            "vor dem ersten Anschlag ist es still"
        );
        for schritt in [2usize, 6, 15, 18, 22, 31] {
            let einsatz = schritt * SCHRITT_FRAMES as usize;
            let hoechste = spitze(&pcm, einsatz, einsatz + 2_400);
            assert!(
                hoechste > 0.01,
                "am Anschlag {einsatz} klingt es nicht: {hoechste}"
            );
        }

        let am_musterende = spitze(&pcm, frames - 480, frames);
        eprintln!(
            "RENDERN frames={frames} laenge={laenge} ausklang_frames={} \
             spitze_am_musterende={am_musterende} spitze_am_dateiende={} spitze_gesamt={}",
            laenge - frames,
            spitze(&pcm, laenge.saturating_sub(480), laenge),
            spitze(&pcm, 0, laenge),
        );
        assert!(laenge >= frames, "die Datei trägt alle Durchläufe");
        assert!(!endet_im_ton(&pcm), "die Datei endet ausgeklungen");
        if am_musterende >= 0.01 {
            assert!(
                laenge > frames,
                "klingt es am Musterende, folgt ein Ausklang"
            );
            // Kontrolle: Am Musterende gekappt, schlägt der Melder an.
            assert!(
                endet_im_ton(&pcm[..frames * 2]),
                "der Melder muss einen abgeschnittenen Ausklang finden"
            );
        }
    }

    /// Was sich nicht rechnen lässt, wird abgewiesen statt still gerechnet.
    #[test]
    fn leeres_muster_null_durchlaeufe_und_fehlender_sequenzer_fallen_auf() {
        let leer = compile_sequencer_render(&studio_projekt(&[]), 1, BEAT_RATE).expect("Plan");
        assert_eq!(
            leer.timeline.event_count(),
            0,
            "ein leeres Muster hat kein Ereignis"
        );
        let voll = compile_sequencer_render(&studio_projekt(&[0]), 1, BEAT_RATE).expect("Plan");
        assert!(
            voll.timeline.event_count() > 0,
            "Kontrolle: eine Note ist ein Ereignis"
        );
        assert_eq!(voll.frames, TAKT_FRAMES);

        assert!(compile_sequencer_render(&studio_projekt(&[0]), 0, BEAT_RATE).is_err());
        let mut ohne = studio_projekt(&[0]);
        ohne.global_sequencer = None;
        assert!(compile_sequencer_render(&ohne, 1, BEAT_RATE).is_err());
    }

    /// Ein Studio-Projekt mit einem einzigen Muster von 160 Takten bei 120 BPM: zwei
    /// Noten in Takt 1, eine im letzten Takt.
    fn projekt_160_takte() -> Project {
        let mut p = studio_projekt(&[0, 4]);
        let spielend = p
            .global_sequencer
            .as_ref()
            .expect("globaler Sequenzer")
            .state
            .playing_pattern_id
            .clone();
        let muster = p
            .patterns
            .iter_mut()
            .find(|m| m.id == spielend)
            .expect("spielendes Muster");
        muster.length = MusicalTime::ticks(160 * 3840);
        let mut letzte = muster.notes[0].clone();
        letzte.id = ObjectId("render-note-letzter-takt".into());
        letzte.start = MusicalTime::ticks(159 * 3840);
        letzte.original_start = Some(letzte.start);
        muster.notes.push(letzte);
        p.validate().expect("gültiges Projekt");
        p
    }

    /// Der Anschlag im letzten Takt ist dabei — nichts endet bei sechzehn Takten.
    #[test]
    fn hundertsechzig_takte_mal_ein_durchlauf_sind_die_volle_dauer() {
        let p = projekt_160_takte();
        let mass = sequenz_mass(&p, None).expect("Mass");
        assert!(!mass.kette);
        assert!((mass.takte_je_durchlauf() - 160.0).abs() < 1e-12);
        assert!(mass.deckt_sich(160, 1));

        let ganz = compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(160), BEAT_RATE)
            .expect("160 Takte");
        assert_eq!(
            ganz.frames,
            160 * TAKT_FRAMES,
            "160 Takte bei 120 BPM sind 320 s"
        );
        let einmal =
            compile_sequencer_render_laenge(&p, None, Renderlaenge::Durchlaeufe(1), BEAT_RATE)
                .expect("ein Durchlauf");
        assert_eq!(
            einmal.frames, ganz.frames,
            "160 Takte sind hier genau ein Durchlauf"
        );
        // Der Plan vor dem Übersetzen zählt dieselben Frames.
        let ende = sequenz_ende(&mass, Renderlaenge::Takte(160)).expect("Ende");
        assert_eq!(
            sequenz_frames(&mass, ende, BEAT_RATE).expect("Frames"),
            ganz.frames
        );
        // Vier Takte sind vier Takte, nicht vier Durchläufe …
        let vier = compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(4), BEAT_RATE)
            .expect("4 Takte");
        assert_eq!(vier.frames, 4 * TAKT_FRAMES);
        // … und vier Durchläufe sind vorab eindeutig 640 Takte.
        let vier_mal = sequenz_ende(&mass, Renderlaenge::Durchlaeufe(4)).expect("Ende");
        assert_eq!(
            sequenz_frames(&mass, vier_mal, BEAT_RATE).expect("Frames"),
            640 * TAKT_FRAMES
        );

        let frames = ganz.frames;
        let anschlaege = einsaetze(BlockPlanner::new(ganz.timeline).expect("Planer"), frames);
        assert_eq!(
            anschlaege.len(),
            3,
            "zwei Noten in Takt 1, eine im letzten: {anschlaege:?}"
        );
        assert!(
            anschlaege[2].abs_diff(159 * TAKT_FRAMES) <= 1,
            "der Anschlag im letzten Takt ist dabei: {anschlaege:?}"
        );
        // Kontrolle: Bei vier Takten liegt er dahinter und fehlt.
        let vier_frames = vier.frames;
        assert_eq!(
            einsaetze(
                BlockPlanner::new(vier.timeline).expect("Planer"),
                vier_frames
            )
            .len(),
            2
        );
    }

    /// Lange Musik braucht keinen langen PCM-Arbeitsvorrat.
    #[test]
    fn plan_nennt_die_laenge_mit_begrenztem_arbeitsvorrat() {
        let p = projekt_160_takte();
        let grenze: u64 = 192 * 1024 * 1024;
        let ganz = Laengenwunsch {
            takte: Some(160),
            durchlaeufe: None,
            nahtlos: false,
        };
        let (_, bericht, bedarf) =
            plane_dokument(&p, None, ganz, "projekt", "Lang", grenze).expect("Streaming");
        assert_eq!(bericht.frames, 15_360_000);
        assert!(bedarf < 64 * 1024 * 1024);
        // Ohne Angabe ist es ein Durchlauf — also wieder die ganzen 160 Takte.
        let vorgabe = plane_dokument(
            &p,
            None,
            Laengenwunsch::default(),
            "projekt",
            "Lang",
            grenze,
        )
        .expect("ein Durchlauf ist die ganze Folge");
        assert_eq!(vorgabe.1.frames, bericht.frames);

        // 60 Takte bei 120 BPM passen trotz der 16er-Grenze des Rasters:
        // Die Dokumentquelle wird nach wirklichem Arbeitsbedarf begrenzt.
        let mut kuerzer = p.clone();
        let muster = kuerzer
            .patterns
            .iter_mut()
            .find(|m| m.length == MusicalTime::ticks(160 * 3840))
            .unwrap();
        muster.length = MusicalTime::ticks(60 * 3840);
        muster
            .notes
            .retain(|n| n.start < MusicalTime::ticks(60 * 3840));
        let (plan, bericht, _) = plane_dokument(
            &kuerzer,
            None,
            Laengenwunsch {
                takte: Some(60),
                durchlaeufe: Some(1),
                nahtlos: false,
            },
            "projekt",
            "Kuerzer",
            grenze,
        )
        .expect("60 Takte passen bei 120 BPM");
        assert_eq!(plan.frames, 5_760_000);
        assert_eq!(bericht.frames, plan.frames);
        assert_eq!(bericht.dauer_s(), 120.0);
        assert_eq!(bericht.durchlaeufe, 1.0);

        let sechzehn = Laengenwunsch {
            takte: Some(16),
            durchlaeufe: None,
            nahtlos: false,
        };
        let (plan, bericht, bedarf) =
            plane_dokument(&p, None, sechzehn, "projekt", "Lang", grenze).expect("16 Takte passen");
        assert_eq!(bericht.frames, 16 * TAKT_FRAMES);
        assert_eq!(plan.frames, bericht.frames);
        assert_eq!((bericht.quelle, bericht.umfang), ("projekt", "muster"));
        assert!((bericht.takte - 16.0).abs() < 1e-12);
        assert!(
            (bericht.durchlaeufe - 0.1).abs() < 1e-12,
            "16 von 160 Takten sind ein Zehntel Durchlauf"
        );
        assert!((bericht.ausklang_max_s - 10.0).abs() < 1e-12);
        assert!(bedarf <= grenze);
        // Kontrolle des Arbeitsraums: knapp unter dem Bedarf abgelehnt, mit Satz.
        let eng =
            plane_dokument(&p, None, sechzehn, "projekt", "Lang", bedarf - 1).expect_err("zu eng");
        assert!(
            eng.contains("MiB Arbeitsspeicher") && eng.contains("Gerechnet wurde nichts"),
            "{eng}"
        );
        // Widersprüchliche Felder: nichts wird übersetzt, ein Satz sagt warum.
        let widerspruch = Laengenwunsch {
            takte: Some(4),
            durchlaeufe: Some(1),
            nahtlos: false,
        };
        let satz = plane_dokument(&p, None, widerspruch, "projekt", "Lang", grenze)
            .expect_err("Widerspruch");
        assert!(
            satz.contains("widersprechen sich") && satz.contains("160 Takte"),
            "{satz}"
        );
    }

    /// „Nahtlos“: Die Datei hat genau die Länge ihrer Durchläufe, davor liegt ein Vorlauf aus ganzen Fassungen, so
    /// lang wie der längste Ausklang, und am Ende kommt keiner dazu. Takte zählen, wenn sie ganze Durchläufe sind;
    /// sonst sagt es ein Satz.
    #[test]
    fn nahtlos_rechnet_einen_vorlauf_und_nennt_keinen_ausklang() {
        let grenze: u64 = 192 * 1024 * 1024;
        let plane = |p: &Project, takte, durchlaeufe, nahtlos| {
            let wunsch = Laengenwunsch {
                takte,
                durchlaeufe,
                nahtlos,
            };
            plane_dokument(p, None, wunsch, "projekt", "Naht", grenze)
        };
        let p = studio_projekt(&[8, 15]);
        let (plan, bericht, _) = plane(&p, None, Some(2), true).expect("nahtlos");
        let zehn_sekunden = FAHNE_MAX_S * u64::from(BEAT_RATE);
        assert!(plan.nahtlos);
        assert_eq!(plan.frames, 2 * TAKT_FRAMES);
        assert_eq!(
            plan.vorlauf_frames % plan.frames,
            0,
            "der Vorlauf besteht aus ganzen Fassungen"
        );
        assert!(plan.vorlauf_frames >= zehn_sekunden);
        assert!(plan.vorlauf_frames < zehn_sekunden + plan.frames);
        assert_eq!(bericht.frames, plan.frames);
        assert_eq!(bericht.ausklang_max_s, 0.0);

        let (gewohnt, bericht, _) = plane(&p, None, Some(2), false).expect("gewohnt");
        assert!(!gewohnt.nahtlos);
        assert_eq!((gewohnt.vorlauf_frames, gewohnt.frames), (0, plan.frames));
        assert_eq!(bericht.ausklang_max_s, 10.0);

        // Drei Takte sind hier drei Durchläufe; 16 von 160 Takten schließen nicht.
        let (plan, _, _) = plane(&p, Some(3), None, true).expect("drei ganze Durchläufe");
        assert_eq!(plan.frames, 3 * TAKT_FRAMES);
        let satz = plane(&projekt_160_takte(), Some(16), None, true).expect_err("mittendrin");
        assert!(
            satz.contains("ganze Durchläufe") && satz.contains("160 Takte"),
            "{satz}"
        );

        // Der bearbeitete Platz allein und ein Stemsatz sagen ab, statt etwas anderes zu rechnen.
        let nahtlos = Laengenwunsch {
            nahtlos: true,
            ..Default::default()
        };
        assert!(raster_takte(nahtlos).is_err_and(|satz| satz.contains("Nahtlos")));
        assert!(raster_takte(Laengenwunsch::default()).is_ok());
        assert!(pruefe_nahtlos(nahtlos, true).is_err_and(|satz| satz.contains("Stemsatz")));
        assert!(pruefe_nahtlos(nahtlos, false).is_ok());
        assert!(pruefe_nahtlos(Laengenwunsch::default(), true).is_ok());
    }

    /// Eine nahtlose Datei klingt wie die Schleife: Der Kick auf der letzten Sechzehntel klingt über die Naht, der
    /// Anfang der Datei trägt seinen Rest, und die Welle springt dort nicht. Kontrolle: Im gewohnten Render beginnt
    /// die Datei still, und hinten hängt der Ausklang.
    #[test]
    fn nahtlos_traegt_den_ausklang_am_anfang() {
        let p = studio_projekt(&[8, 15]);
        let rendere = |nahtlos: bool| {
            let wunsch = Laengenwunsch {
                takte: None,
                durchlaeufe: Some(2),
                nahtlos,
            };
            let (plan, _, _) =
                plane_dokument(&p, None, wunsch, "projekt", "Naht", 192 * 1024 * 1024)
                    .expect("Plan");
            let mut pcm: Vec<f32> = Vec::new();
            crate::audio::mustervorhoeren::rendere_roh_stream(
                plan,
                &[],
                &mut || false,
                &mut |block| {
                    pcm.extend_from_slice(block);
                    Ok(())
                },
            )
            .expect("Render");
            pcm
        };
        let runde = TAKT_FRAMES as usize * 2;
        let spitze = |pcm: &[f32]| pcm.iter().fold(0.0f32, |m, v| m.max(v.abs()));
        let anfang = 2 * 1_200;
        let naht = rendere(true);
        assert_eq!(naht.len(), 2 * runde, "zwei Durchläufe, kein Ausklang");
        let laut = spitze(&naht);
        assert!(laut > 0.01, "der Kick klingt");
        assert!(
            spitze(&naht[..anfang]) > laut * 0.05,
            "am Anfang liegt der Rest des Kicks von Schritt 16: {} von {laut}",
            spitze(&naht[..anfang])
        );
        // Die Phase dieses Kicks läuft über die Anschläge weiter und steht am Ende anders als am Anfang.
        let sprung = (naht[0] - naht[naht.len() - 2]).abs();
        assert!(
            sprung < laut * 0.01,
            "die Naht springt um {sprung} von {laut}"
        );
        let gewohnt = rendere(false);
        assert!(gewohnt.len() > 2 * runde, "hinten hängt der Ausklang");
        assert!(
            spitze(&gewohnt[..anfang]) < laut * 1e-3,
            "Kontrolle: ohne Vorlauf beginnt die Datei still, {}",
            spitze(&gewohnt[..anfang])
        );
    }

    /// Ein Feld bedeutet immer dasselbe: ohne Angabe ein Durchlauf, `durchlaeufe`
    /// zählt Durchläufe, `takte` Takte; beide zusammen nur, wenn sie dieselbe Länge
    /// nennen. Beim Raster ist ein Durchlauf ein Takt, die Vorgabe bleibt vier Takte,
    /// die Grenze sechzehn.
    #[test]
    fn takte_und_durchlaeufe_loesen_sich_eindeutig_auf() {
        let mass = Sequenzmass {
            durchlauf: MusicalTime::ticks(3 * 3840),
            tempo_bpm: 120.0,
            kette: true,
        };
        let w = |takte, durchlaeufe| Laengenwunsch {
            takte,
            durchlaeufe,
            nahtlos: false,
        };
        assert_eq!(
            loese_laenge(&mass, w(None, None)),
            Ok(Renderlaenge::Durchlaeufe(1))
        );
        assert_eq!(
            loese_laenge(&mass, w(None, Some(4))),
            Ok(Renderlaenge::Durchlaeufe(4))
        );
        assert_eq!(
            loese_laenge(&mass, w(Some(4), None)),
            Ok(Renderlaenge::Takte(4))
        );
        assert_eq!(
            loese_laenge(&mass, w(Some(6), Some(2))),
            Ok(Renderlaenge::Durchlaeufe(2))
        );
        let satz = loese_laenge(&mass, w(Some(4), Some(2))).unwrap_err();
        assert!(
            satz.contains("widersprechen sich") && satz.contains("3 Takte"),
            "{satz}"
        );
        for falsch in [
            w(Some(0), None),
            w(None, Some(0)),
            w(Some(4097), None),
            w(None, Some(257)),
        ] {
            assert!(loese_laenge(&mass, falsch).is_err(), "{falsch:?}");
        }
        let leer = Sequenzmass {
            durchlauf: MusicalTime::ZERO,
            ..mass
        };
        assert!(
            loese_laenge(&leer, w(Some(4), None)).is_err(),
            "eine Folge ohne Länge rechnet nichts"
        );

        assert_eq!(raster_takte(w(None, None)), Ok(VORGABE_TAKTE));
        assert_eq!(raster_takte(w(Some(16), None)), Ok(16));
        assert_eq!(
            raster_takte(w(None, Some(3))),
            Ok(3),
            "beim Raster ist ein Durchlauf ein Takt"
        );
        assert_eq!(raster_takte(w(Some(2), Some(2))), Ok(2));
        assert!(
            raster_takte(w(Some(2), Some(3)))
                .unwrap_err()
                .contains("widersprechen sich")
        );
        assert!(raster_takte(w(Some(17), None)).is_err());
        assert!(raster_takte(w(Some(0), None)).is_err());
    }

    /// Nur die Quelle wählt den Weg: `zielSpitzeDbfs` kommt in dieser Entscheidung
    /// gar nicht vor. Die Zielspitze wird vor allem anderen geprüft.
    #[test]
    fn sequenzer_stream_normalisiert_bitgleich_und_bricht_sauber_ab() {
        let ordner = crate::testordner::Testordner::neu("seq-kurz");
        let register = super::super::ws::exporte::ExportRegister::neu();
        let lauf = register.starte(super::super::protocol::ExportArt::Muster, 1, 1);
        let p = studio_projekt(&[0, 4, 15]);
        let plan = || compile_sequencer_render(&p, 1, BEAT_RATE).unwrap();
        for ziel in [None, Some(-3.0)] {
            let mut referenz =
                crate::audio::mustervorhoeren::rendere_roh(plan(), &[], &mut || false).unwrap();
            let spitze = normalisiere_spitze(&mut referenz, ziel, &mut || false).unwrap();
            let g = streaming::rechne_und_schreibe_in(
                ordner.pfad(),
                plan(),
                &[],
                Some("beat"),
                ziel,
                true,
                None,
                &lauf,
                &mut || false,
                None,
            )
            .unwrap();
            let wav = crate::decode::lade(&g.pfad).unwrap();
            assert_eq!(wav.frames() * 2, referenz.len());
            for (i, f) in referenz.as_chunks::<2>().0.iter().enumerate() {
                let (l, r) = wav.frame(i);
                assert_eq!([l.to_bits(), r.to_bits()], f.map(f32::to_bits));
            }
            assert_eq!(g.spitze.to_bits(), spitze.to_bits());
        }
        let vorher = std::fs::read(ordner.join("beat.wav")).unwrap();
        let mut empfaenger = register.abonnieren();
        let r = streaming::rechne_und_schreibe_in(
            ordner.pfad(),
            plan(),
            &[],
            Some("beat"),
            None,
            true,
            None,
            &lauf,
            &mut || {
                while let Ok(event) = empfaenger.try_recv() {
                    if matches!(event,Event::ExportFortschritt{frames:Some(n),..} if n>=65_536) {
                        return true;
                    }
                }
                false
            },
            None,
        );
        assert!(r.is_err());
        assert_eq!(std::fs::read(ordner.join("beat.wav")).unwrap(), vorher);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 1);
    }

    #[test]
    fn streaming_herkunft_bleibt_atomar_und_aendert_keine_audiodaten() {
        let ordner = crate::testordner::Testordner::neu("streaming-herkunft");
        let register = super::super::ws::exporte::ExportRegister::neu();
        let lauf = register.starte(super::super::protocol::ExportArt::Muster, 1, 1);
        let p = studio_projekt(&[0, 4, 15]);
        let plan = || compile_sequencer_render(&p, 1, BEAT_RATE).unwrap();
        let herkunft = super::super::seq_herkunft::erstellen(
            &p,
            "Render",
            "render-revision",
            None,
            MusicalTime::ticks(3840),
        )
        .unwrap();
        let render = |herkunft| {
            streaming::rechne_und_schreibe_in(
                ordner.pfad(),
                plan(),
                &[],
                Some("beat"),
                None,
                true,
                None,
                &lauf,
                &mut || false,
                herkunft,
            )
        };
        let g = render(None).unwrap();
        let ohne = std::fs::read(&g.pfad).unwrap();
        render(Some(&herkunft)).unwrap();
        let mit = std::fs::read(&g.pfad).unwrap();
        assert_eq!(&mit[8..ohne.len()], &ohne[8..]);
        assert_eq!(&mit[ohne.len()..ohne.len() + 4], b"hdsq");
        assert_eq!(
            u32::from_le_bytes(mit[4..8].try_into().unwrap()) as usize + 8,
            mit.len()
        );
        let laenge =
            u32::from_le_bytes(mit[ohne.len() + 4..ohne.len() + 8].try_into().unwrap()) as usize;
        let daten: serde_json::Value =
            serde_json::from_slice(&mit[ohne.len() + 8..ohne.len() + 8 + laenge]).unwrap();
        assert_eq!(daten, serde_json::to_value(&herkunft).unwrap());
        // Ein Fehler im Metadatenabschluss darf die vorhandene Datei nicht ersetzen.
        let mut ungueltig = daten;
        ungueltig["revision"] = serde_json::json!("");
        let ungueltig = serde_json::from_value(ungueltig).unwrap();
        assert!(render(Some(&ungueltig)).is_err());
        assert_eq!(std::fs::read(&g.pfad).unwrap(), mit);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 1);
    }

    /// Ein vorhandenes Ziel ohne Ersatzwunsch scheitert vor dem Render.
    #[test]
    fn beat_mit_endpruefung_und_familie_nur_auf_wunsch() {
        let ordner = crate::testordner::Testordner::neu("beat-familie");
        let register = super::super::ws::exporte::ExportRegister::neu();
        let lauf = register.starte(super::super::protocol::ExportArt::Muster, 1, 1);
        let p = studio_projekt(&[0, 4, 15]);
        let plan = || compile_sequencer_render(&p, 1, BEAT_RATE).unwrap();
        let ohne = streaming::rechne_und_schreibe_in(
            ordner.pfad(),
            plan(),
            &[],
            Some("ohne"),
            None,
            false,
            None,
            &lauf,
            &mut || false,
            None,
        )
        .unwrap();
        let pruefung = ohne.endpruefung.as_ref().expect("geprüft");
        assert_eq!(pruefung.frames, ohne.frames);
        assert!(ohne.familie.is_none());
        assert!(!crate::schnitt::exportfamilie::manifest_pfad(&ohne.pfad).exists());
        let kontext = crate::ressourcen::renderherkunft::Renderkontext {
            projekt: "Studio".into(),
            revision: "r1".into(),
            edit_revision: 7,
            spur_id: None,
            datei: None,
        };
        let mit = streaming::rechne_und_schreibe_in(
            ordner.pfad(),
            plan(),
            &[],
            Some("mit"),
            None,
            false,
            Some(streaming::Familienwunsch {
                kontext: Some(kontext),
            }),
            &lauf,
            &mut || false,
            None,
        )
        .unwrap();
        let manifest = mit.familie.clone().expect("Familie auf Wunsch");
        let f: crate::schnitt::exportfamilie::Exportfamilie =
            serde_json::from_slice(&std::fs::read(&manifest).unwrap()).unwrap();
        assert!(f.musikalische_fassung.starts_with("Studio@r1:"));
        assert_eq!(&f.dateien[0].pruefung, mit.endpruefung.as_ref().unwrap());
        // Ein vorhandener Beat ohne Ersatzwunsch scheitert vor dem Render — kein Fortschritt.
        let mut empfaenger = register.abonnieren();
        let e = streaming::rechne_und_schreibe_in(
            ordner.pfad(),
            plan(),
            &[],
            Some("ohne"),
            None,
            false,
            None,
            &lauf,
            &mut || false,
            None,
        )
        .unwrap_err();
        assert!(e.contains("existiert bereits"), "{e}");
        assert!(
            !std::iter::from_fn(|| empfaenger.try_recv().ok()).any(|e| matches!(
                e,
                Event::ExportFortschritt {
                    frames: Some(_),
                    ..
                }
            )),
            "vor dem Render abgewiesen"
        );
        let mut namen: Vec<_> = std::fs::read_dir(ordner.pfad())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        namen.sort();
        assert_eq!(namen, ["mit.wav", "mit.wav.familie.json", "ohne.wav"]);
    }

    /// Schwer (30,7 Mio. Frames, rund 245 MB): läuft nicht mit den übrigen Proben. Start
    /// von Hand: `cargo test -p hades-engine langer_sequenzerexport -- --ignored`
    #[test]
    #[ignore = "schwer: ~245 MB; von Hand mit --ignored"]
    fn langer_sequenzerexport_ueber_192_mib_traegt_den_letzten_takt() {
        use std::io::{Read, Seek, SeekFrom};
        let ordner = crate::testordner::Testordner::neu("seq-lang");
        let p = projekt_160_takte();
        let plan =
            compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(320), BEAT_RATE).unwrap();
        let frames = plan.frames;
        assert!(frames * 8 > 192 * 1024 * 1024);
        assert!(
            crate::audio::mustervorhoeren::arbeitsbytes_stream(&plan).unwrap() < 64 * 1024 * 1024
        );
        let register = super::super::ws::exporte::ExportRegister::neu();
        let mut empfaenger = register.abonnieren();
        let lauf = register.starte(super::super::protocol::ExportArt::Muster, 1, 1);
        let g = streaming::rechne_und_schreibe_in(
            ordner.pfad(),
            plan,
            &[],
            Some("lang"),
            None,
            false,
            None,
            &lauf,
            &mut || false,
            None,
        )
        .unwrap();
        assert!(g.frames >= frames);
        let mut datei = std::fs::File::open(&g.pfad).unwrap();
        assert_eq!(datei.metadata().unwrap().len(), 44 + g.frames * 8);
        datei
            .seek(SeekFrom::Start(44 + (319 * TAKT_FRAMES + 1000) * 8))
            .unwrap();
        let mut block = [0u8; 4096];
        datei.read_exact(&mut block).unwrap();
        assert!(
            block
                .as_chunks::<4>()
                .0
                .iter()
                .any(|b| f32::from_le_bytes(*b).abs() > 0.01)
        );
        let mut finaler_stand = false;
        loop {
            match empfaenger.try_recv() {
                Ok(e) => {
                    if matches!(e,Event::ExportFortschritt{frames:Some(n),frames_gesamt:Some(total),..} if n==g.frames && total==n)
                    {
                        finaler_stand = true;
                    }
                }
                Err(tokio::sync::broadcast::error::TryRecvError::Lagged(_)) => continue,
                Err(_) => break,
            }
        }
        assert!(finaler_stand);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 1);
    }

    #[test]
    fn nur_die_quelle_waehlt_den_renderweg() {
        use crate::deck::DeckId;
        assert!(!ueber_ereignisleitung(None, None), "ohne Quelle das Raster");
        assert!(ueber_ereignisleitung(Some("Mein Beat"), None));
        assert!(ueber_ereignisleitung(None, Some(DeckId::B)));
        assert!(pruefe_zielspitze(None).is_ok());
        assert!(pruefe_zielspitze(Some(-3.0)).is_ok());
        assert!(pruefe_zielspitze(Some(0.5)).is_err());
        assert!(pruefe_zielspitze(Some(f32::NAN)).is_err());
    }

    /// Der Plan auf dem Draht: `seqRenderPlan` nennt Frames und Sekunden, bevor
    /// gerechnet wird — Felder in camelCase.
    #[test]
    fn der_plan_steht_mit_frames_und_sekunden_auf_dem_draht() {
        let bericht = Renderbericht {
            quelle: "projekt",
            umfang: "kette",
            takte: 160.0,
            durchlaeufe: 1.0,
            takte_je_durchlauf: 160.0,
            frames: 160 * TAKT_FRAMES,
            bpm: 120.0,
            ausklang_max_s: 10.0,
            abgriffe: None,
            schaetzung_s: None,
        };
        let wert = serde_json::to_value(bericht.ereignis(7)).expect("serialisierbar");
        assert_eq!(wert["type"], "seqRenderPlan");
        assert_eq!(wert["id"], 7);
        assert_eq!(wert["quelle"], "projekt");
        assert_eq!(wert["umfang"], "kette");
        assert_eq!(wert["takte"], 160.0);
        assert_eq!(wert["durchlaeufe"], 1.0);
        assert_eq!(wert["takteJeDurchlauf"], 160.0);
        assert_eq!(wert["frames"], 15_360_000);
        assert_eq!(wert["abtastrate"], 48_000);
        assert_eq!(wert["dauerS"], 320.0);
        assert_eq!(wert["ausklangMaxS"], 10.0);
        assert_eq!(wert["bpm"], 120.0);
        assert!(
            bericht
                .beschreibung()
                .starts_with("160 Takte = 1 Durchlauf der Kette bei 120 BPM, 320,00 s"),
            "{}",
            bericht.beschreibung()
        );
    }
}
