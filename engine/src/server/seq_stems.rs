//! Ausschließlich im budgetierten Exportworker, niemals im Live-Callback.
//!
//! Ein Render, viele Abgriffe. Ein Lauf rechnet alle Projektionen
//! (`rendere_abgriffe_stream`), die Dateien entstehen blockweise auf der Platte, und die
//! Summenprüfung läuft Block für Block mit.
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::audio::MIX_RUECKWEGE;
use crate::audio::mustervorhoeren::{
    Abgriff, Abgriffsort, arbeitsbytes_abgriffe, rendere_abgriffe_stream,
};
use crate::decode::GeteilterTrack;
use crate::projekt::planung::{PatternPreviewPlan, Renderlaenge, compile_sequencer_render_laenge};
use crate::projekt::{ObjectId, Project, Track};
use crate::schnitt::{ExportDateien, SchnittFehler};

/// So viele Frames sammelt jede Datei, bevor sie schreibt — wenige große statt vieler kleiner
/// Schreibaufrufe bei bis zu ~130 gleichzeitig offenen Dateien.
const SCHREIBPUFFER_FRAMES: usize = 4096;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum SignalAbgriff {
    Instrument,
    VorFader,
    #[default]
    NachKanal,
    /// Wie im Mixer: jede Spur hinter Breite, Pan, Pumpen und Zugpegel, Effektpaar, Raum, Echo und Glanz als eigene
    /// Dateien. Zusammen der Beat ohne Summenkette und Clubfilter.
    Mix,
}

impl SignalAbgriff {
    fn ort(self) -> Abgriffsort {
        match self {
            Self::Instrument => Abgriffsort::Instrument,
            Self::VorFader => Abgriffsort::VorFader,
            Self::NachKanal => Abgriffsort::NachKanal,
            Self::Mix => Abgriffsort::Mixer,
        }
    }
}

/// Die Rückwege des Mixers als Dateien: Endung und Name, in der Reihenfolge der Engine.
const MIXER_RUECKWEGE: [(&str, &str); MIX_RUECKWEGE] = [
    ("effekt", "Effekt"),
    ("raum", "Raum"),
    ("echo", "Echo"),
    ("glanz", "Glanz"),
];

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(
    tag = "art",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum TailRegel {
    Abschneiden,
    Fest { sekunden: f64 },
    Schwellwert { dbfs: f64, max_sekunden: f64 },
}
impl Default for TailRegel {
    fn default() -> Self {
        Self::Schwellwert {
            dbfs: -60.0,
            max_sekunden: 10.0,
        }
    }
}
impl TailRegel {
    pub(super) fn frames(&self, rate: u32) -> Result<usize, String> {
        let seconds = match *self {
            Self::Abschneiden => 0.0,
            Self::Fest { sekunden } => sekunden,
            Self::Schwellwert { dbfs, max_sekunden } => {
                if !dbfs.is_finite() || !(-120.0..=-20.0).contains(&dbfs) {
                    return Err("Tail-Schwellwert braucht -120 bis -20 dBFS".into());
                }
                max_sekunden
            }
        };
        if !seconds.is_finite() || !(0.0..=10.0).contains(&seconds) {
            return Err(
                "Stem-Ausklang braucht 0 bis 10 Sekunden; längere Tails werden nicht still gekürzt"
                    .into(),
            );
        }
        Ok((seconds * f64::from(rate)).round() as usize)
    }

    /// Die Schwelle der Regel `schwellwert`, linear. Die anderen Regeln behalten den ganzen Horizont.
    fn schwelle(&self) -> Option<f32> {
        match *self {
            Self::Schwellwert { dbfs, .. } => Some(10.0f64.powf(dbfs / 20.0) as f32),
            _ => None,
        }
    }

    /// Die Regel über ein ganzes PCM — der Vergleich der Tests für die blockweise Rechnung des
    /// Exports (dieselbe Schwelle, derselbe Vergleich, dieselbe Untergrenze `musik`).
    #[cfg(test)]
    fn behalten(&self, pcm: &[f32], musik: usize) -> usize {
        match self.schwelle() {
            Some(threshold) => {
                // Gesamten Horizont durchsuchen: Eine Pause vor einem späten Echo
                // darf niemals als Ende gelten. Kein Fade, kein technischer Vorlauf.
                pcm.as_chunks::<2>()
                    .0
                    .iter()
                    .rposition(|f| f[0].abs().max(f[1].abs()) >= threshold)
                    .map_or(musik, |i| (i + 1).max(musik))
            }
            None => pcm.len() / 2,
        }
    }
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StemGruppe {
    pub name: String,
    pub spuren: Vec<ObjectId>,
}

fn ja() -> bool {
    true
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StemWunsch {
    #[serde(default)]
    pub erwartete_revision: Option<u64>,
    #[serde(default)]
    pub abgriff: SignalAbgriff,
    /// Master wird einmal auf dem gemeinsamen Mix gerechnet, nie je Stem.
    #[serde(default)]
    pub master: bool,
    #[serde(default)]
    pub tail: TailRegel,
    #[serde(default = "ja")]
    pub einzelspuren: bool,
    #[serde(default)]
    pub gruppen: Vec<StemGruppe>,
    /// None übernimmt gespeicherte Sends; [] hält alle Spuren trocken.
    #[serde(default)]
    pub send_spuren: Option<Vec<ObjectId>>,
    /// Ein Familienmanifest neben der Hauptdatei — nur auf Wunsch, Vorgabe aus.
    #[serde(default)]
    pub familie: bool,
}

impl StemWunsch {
    pub(super) fn pruefe(&self, tracks: &[Track]) -> Result<(), String> {
        self.tail.frames(crate::muster::BEAT_RATE)?;
        if tracks.is_empty() || self.gruppen.len() > 32 {
            return Err("Stemexport braucht Instrumentspuren und höchstens 32 Gruppen".into());
        }
        let check_ids = |ids: &[ObjectId]| -> Result<(), String> {
            for (i, id) in ids.iter().enumerate() {
                if !tracks.iter().any(|t| &t.id == id) || ids[..i].contains(id) {
                    return Err(format!(
                        "Stem-Spur {} fehlt in der Folge oder ist doppelt",
                        id.0
                    ));
                }
            }
            Ok(())
        };
        if let Some(ids) = &self.send_spuren {
            check_ids(ids)?;
        }
        let mut assigned = Vec::new();
        let mut names = Vec::new();
        for group in &self.gruppen {
            if group.name.trim().is_empty()
                || group.name.len() > 80
                || group.name.chars().any(char::is_control)
                || names.contains(&group.name.to_lowercase())
                || group.spuren.is_empty()
            {
                return Err(
                    "Stemgruppen brauchen eindeutige Namen und mindestens eine Spur".into(),
                );
            }
            names.push(group.name.to_lowercase());
            check_ids(&group.spuren)?;
            for id in &group.spuren {
                if assigned.contains(id) {
                    return Err(format!("Spur {} gehört zu mehreren Stemgruppen", id.0));
                }
                assigned.push(id.clone());
            }
        }
        if !self.einzelspuren && tracks.iter().any(|t| !assigned.contains(&t.id)) {
            return Err(
                "Ohne Einzelspuren müssen die Gruppen jede Spur der Folge genau einmal enthalten"
                    .into(),
            );
        }
        Ok(())
    }

    /// Wie viele Abgriffe der Einlauf höchstens rechnet: Referenz, je Spur trocken und voll, ein
    /// gemeinsamer Sendeingang und die Gruppen; im Mixer Referenz, je Spur einer und die Rückwege.
    fn abgriffe_hoechstens(&self, spuren: usize) -> usize {
        (2 + 2 * spuren).max(1 + spuren + MIX_RUECKWEGE) + self.gruppen.len()
    }

    /// Der Arbeitsbedarf hängt nicht an der Musikdauer: ein Lauf, je Abgriff ein Block, je
    /// Datei ein Schreibpuffer; das PCM liegt auf der Platte. Mit Master dazu der Offline-Mixer
    /// des Masterstroms.
    pub(super) fn arbeitsbytes(&self, plan: &PatternPreviewPlan) -> Result<u64, String> {
        self.pruefe(&plan.tracks)?;
        let abgriffe = self.abgriffe_hoechstens(plan.tracks.len());
        let dateien = abgriffe as u64 + 1;
        arbeitsbytes_abgriffe(plan, abgriffe)?
            .checked_add(dateien * SCHREIBPUFFER_FRAMES as u64 * 2 * size_of::<f32>() as u64)
            .and_then(|n| n.checked_add(if self.master { 32 * 1024 * 1024 } else { 0 }))
            .ok_or_else(|| "Stem-Arbeitsbedarf ist zu groß".into())
    }

    /// Die Zahl, an der die Dauer eines Stemexports hängt: Abgriffe je Frame. Die Oberfläche
    /// und der MCP-Adapter schätzen damit vorab und setzen ihre Frist.
    pub(super) fn abgriffe(&self, plan: &PatternPreviewPlan, dokument: &Project) -> u32 {
        let mit_return = plan
            .tracks
            .iter()
            .filter(|t| hat_kanalreturn(t, self.abgriff))
            .count();
        let gemeinsam = match (self.abgriff, plan.busse.as_ref()) {
            (SignalAbgriff::Mix, Some(b)) => b.rueckwege().iter().filter(|an| **an).count(),
            _ => usize::from(gemeinsamer_effekt(dokument, self.abgriff).is_some()),
        };
        (1 + plan.tracks.len() + mit_return + gemeinsam + self.gruppen.len()) as u32
    }
}

/// Rechenzeit je Spur und Frame (Stimmen samt vollem und trockenem Kanal), in Nanosekunden:
/// ein Ansatz, keine Messung.
const NS_JE_SPURFRAME: f64 = 60.0;
/// Rechenzeit je Abgriff und Frame (Summieren, Schreiben, Endprüfung der Datei), in Nanosekunden.
const NS_JE_ABGRIFFFRAME: f64 = 40.0;
/// Der langsamste Zielrechner gegen den Referenzrechner — die Schätzung gilt für ihn,
/// damit eine Frist dort nicht reißt (bis 2,5-fach).
const ZIELRECHNER_FAKTOR: f64 = 2.5;

/// Geschätzte Rechenzeit eines Stemexports in Sekunden, am langsamsten Zielrechner: Frames samt
/// Ausklang mal (Spuren und Abgriffe). Eine Schätzung, keine Zusage.
pub(super) fn schaetzung_s(frames: u64, spuren: usize, abgriffe: u32) -> f64 {
    let ns = frames as f64
        * (spuren as f64 * NS_JE_SPURFRAME + f64::from(abgriffe) * NS_JE_ABGRIFFFRAME);
    (ns * 1e-9 * ZIELRECHNER_FAKTOR).max(1.0)
}

/// Ob eine Spur einen eigenen Kanalreturn bekommt: ein additiver Echo-/Hall-Send, der klingt.
fn hat_kanalreturn(track: &Track, abgriff: SignalAbgriff) -> bool {
    // Im Mixer gehören Echo und Hall des Kanals zu seiner Spur.
    !matches!(abgriff, SignalAbgriff::Instrument | SignalAbgriff::Mix)
        && track.channel.effect_send > 0.0
        && track
            .channel
            .effects
            .iter()
            .any(|e| e.enabled && !e.bypassed && e.mix > 0.0 && !e.kind.ist_vollsignal_insert())
}

/// Der gemeinsame Sequenzer-Effekt (`mixer.sequencer_effect`), soweit er klingt.
fn gemeinsamer_effekt(
    dokument: &Project,
    abgriff: SignalAbgriff,
) -> Option<&crate::projekt::Effect> {
    // Im Mixer kommt das Effektpaar des Sequenzers aus den Bussen selbst.
    if matches!(abgriff, SignalAbgriff::Instrument | SignalAbgriff::Mix) {
        return None;
    }
    dokument
        .mixer
        .sequencer_effect
        .as_ref()
        .filter(|e| e.enabled && !e.bypassed && e.mix > 0.0)
}

/// Der Stand für „Wie im Mixer“. Zurück kommt der Stand ohne Summenkette und Clubfilter und, was davon
/// in diesem Stück an ist.
pub(super) fn ohne_summenwege(
    dokument: &Project,
    deck: Option<u8>,
) -> (Project, Vec<&'static str>) {
    let mut p = dokument.clone();
    let mut ohne = Vec::new();
    // Auch die Fahrten auf den Clubfilter dieses Sequenzers: die der Muster und die im Stück.
    let ziel = match deck {
        None => p.global_sequencer.as_ref().map(|s| s.id.clone()),
        Some(adresse) => p
            .decks
            .iter()
            .find(|d| d.address == adresse)
            .map(|d| d.id.clone()),
    };
    let mut gefahren = false;
    for bahn in &mut p.automation {
        if Some(&bahn.target_id) == ziel.as_ref()
            && bahn.effect_id.is_none()
            && bahn.parameter.starts_with("clubfilter.")
        {
            gefahren |= std::mem::take(&mut bahn.enabled) && !bahn.points.is_empty();
        }
    }
    let zustand = match deck {
        None => p.global_sequencer.as_mut().map(|s| &mut s.state),
        Some(adresse) => p
            .decks
            .iter_mut()
            .find(|d| d.address == adresse)
            .and_then(|d| d.sequencer.as_mut()),
    };
    let Some(zustand) = zustand else {
        return (p, ohne);
    };
    for glied in &mut zustand.chain {
        gefahren |= !std::mem::take(&mut glied.sweeps).is_empty() && zustand.chain_enabled;
    }
    if let Some(mix) = &mut zustand.mix {
        if mix.summe.aktiv {
            ohne.push("summenkette");
        }
        gefahren |= mix
            .regler
            .get("clubfilter.position")
            .is_some_and(|w| *w != 0.0);
        mix.summe.aktiv = false;
        mix.regler
            .retain(|kennung, _| !kennung.starts_with("clubfilter."));
    }
    if gefahren {
        ohne.push("clubfilter");
    }
    (p, ohne)
}

/// Kanonischen Snapshot begrenzt puffern und zugleich hashen. Auch während
/// großer JSON-Dokumente bleibt ein Abbruch prüfbar, ohne eine zweite Vollkopie.
struct SnapshotSchreiber<'a> {
    writer: std::io::BufWriter<std::fs::File>,
    hash: crate::ressourcen::inhaltshash::Inhaltshash,
    abbruch: &'a mut dyn FnMut() -> bool,
}
impl Write for SnapshotSchreiber<'_> {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        if (self.abbruch)() {
            return Err(std::io::Error::other("Stemexport abgebrochen"));
        }
        let n = self.writer.write(bytes)?;
        self.hash.weiter(&bytes[..n]);
        Ok(n)
    }
    fn flush(&mut self) -> std::io::Result<()> {
        self.writer.flush()
    }
}

/// Nur die gerade selbst erzeugte Float-WAV: Kopf prüfen, dann gemeinsam
/// kürzen. Weder Decoder noch fremde Dateien werden hierfür angefasst.
fn kuerze(pfad: &Path, frames: usize) -> Result<(), String> {
    let mut f = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .open(pfad)
        .map_err(|e| e.to_string())?;
    let mut header = [0u8; 44];
    f.read_exact(&mut header).map_err(|e| e.to_string())?;
    if &header[..4] != b"RIFF"
        || &header[8..16] != b"WAVEfmt "
        || &header[36..40] != b"data"
        || header[20..24] != [3, 0, 2, 0]
        || header[34..36] != [32, 0]
    {
        return Err("Stem-Tempdatei hat keinen erwarteten Float-Stereo-WAV-Kopf".into());
    }
    let bytes = u32::try_from(frames.checked_mul(8).ok_or("Stem-WAV ist zu groß")?)
        .map_err(|_| "Stem-WAV ist zu groß")?;
    if u64::from(bytes) + 44 > f.metadata().map_err(|e| e.to_string())?.len() {
        return Err("Stem-Tempdatei ist zu kurz".into());
    }
    f.set_len(u64::from(bytes) + 44)
        .map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(4)).map_err(|e| e.to_string())?;
    f.write_all(&(bytes + 36).to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(40)).map_err(|e| e.to_string())?;
    f.write_all(&bytes.to_le_bytes())
        .map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())
}

pub(super) struct StemErgebnis {
    pub pfad: PathBuf,
    pub manifest: Value,
    pub dauer_s: f64,
    pub spitze: f32,
    pub pruefung: Option<crate::schnitt::endpruefung::Endpruefung>,
    pub familie: Option<PathBuf>,
}

#[derive(Clone, Copy)]
enum Herkunft {
    /// Ein Abgriff des Einlaufs, wie er ist.
    Abgriff(usize),
    /// Kanalreturn: voller Kanal minus trockener Kanal derselben Spur.
    Return { nass: usize, trocken: usize },
    /// Gemeinsamer Return: der Sendeingang durch den gemeinsamen Effekt, nur der Nassanteil.
    Gemeinsam(usize),
}

/// Eine Datei des Exports im Entstehen: ihr Ziel, ihre Tempdatei, ihr Schreiber und ihr Puffer.
struct StemDatei {
    ziel: PathBuf,
    temp: PathBuf,
    art: &'static str,
    name: String,
    spuren: Vec<ObjectId>,
    summe: bool,
    herkunft: Option<Herkunft>,
    schreiber: Option<crate::aufnahme::WavSchreiber>,
    puffer: Vec<f32>,
    spitze: f32,
    pruefung: Option<crate::schnitt::endpruefung::Endpruefung>,
}

impl StemDatei {
    fn schreibe_puffer(&mut self) -> Result<(), String> {
        if let Some(s) = self.schreiber.as_mut()
            && !self.puffer.is_empty()
        {
            s.schreibe(&self.puffer).map_err(|e| e.to_string())?;
        }
        self.puffer.clear();
        Ok(())
    }

    /// Ein Frame in die Datei; nicht endliche Samples brechen den Export ab.
    fn frame(&mut self, l: f32, r: f32) -> Result<(), String> {
        if !l.is_finite() || !r.is_finite() {
            return Err("Stemexport enthält nicht endliche Samples".into());
        }
        self.spitze = self.spitze.max(l.abs()).max(r.abs());
        self.puffer.extend_from_slice(&[l, r]);
        if self.puffer.len() >= SCHREIBPUFFER_FRAMES * 2 {
            self.schreibe_puffer()?;
        }
        Ok(())
    }
}

/// Wie weit der Export ist: Anteil, gerechnete Frames, Frames insgesamt (je Datei).
pub(super) type Stemfortschritt<'a> = dyn FnMut(f32, u64, u64) + 'a;

#[allow(clippy::too_many_arguments)] // Vollständiger unveränderlicher Workerauftrag.
pub(super) fn exportiere(
    ordner: &Path,
    dokument: &Project,
    deck: Option<u8>,
    laenge: Renderlaenge,
    wunsch: &StemWunsch,
    samples: &[(ObjectId, GeteilterTrack)],
    name: &str,
    ersetzen: bool,
    kontext: Option<crate::ressourcen::renderherkunft::Renderkontext>,
    abbruch: &mut dyn FnMut() -> bool,
    fortschritt: &mut Stemfortschritt<'_>,
    bereinigung: &mut dyn FnMut(String),
) -> Result<StemErgebnis, String> {
    let mut paket = ExportDateien::mit_ersatz(ersetzen);
    let result = exportiere_in(
        &mut paket,
        ordner,
        Auftrag {
            dokument,
            deck,
            laenge,
            wunsch,
            samples,
            name,
            kontext,
        },
        abbruch,
        fortschritt,
        bereinigung,
    );
    match result {
        Ok(result) => Ok(result),
        Err(e) => {
            let e = paket.bei_fehler(SchnittFehler::Datei(std::io::Error::other(e)));
            if matches!(e, SchnittFehler::Bereinigung { .. }) {
                bereinigung(e.to_string());
            }
            Err(e.to_string())
        }
    }
}

/// Was ein Stemexport rechnet — unveränderlich für die Dauer des Auftrags.
struct Auftrag<'a> {
    dokument: &'a Project,
    deck: Option<u8>,
    laenge: Renderlaenge,
    wunsch: &'a StemWunsch,
    samples: &'a [(ObjectId, GeteilterTrack)],
    name: &'a str,
    kontext: Option<crate::ressourcen::renderherkunft::Renderkontext>,
}

fn exportiere_in(
    paket: &mut ExportDateien,
    ordner: &Path,
    auftrag: Auftrag<'_>,
    abbruch: &mut dyn FnMut() -> bool,
    fortschritt: &mut Stemfortschritt<'_>,
    bereinigung: &mut dyn FnMut(String),
) -> Result<StemErgebnis, String> {
    let Auftrag {
        dokument,
        deck,
        laenge,
        wunsch,
        samples,
        name,
        kontext,
    } = auftrag;
    if wunsch
        .erwartete_revision
        .is_some_and(|r| r != dokument.edit_revision)
    {
        return Err("Projekt wurde vor dem Stemexport geändert; Stand neu lesen".into());
    }
    let rate = crate::muster::BEAT_RATE;
    let im_mixer = wunsch.abgriff == SignalAbgriff::Mix;
    let (stand, ohne) = if im_mixer {
        let (p, ohne) = ohne_summenwege(dokument, deck);
        (Some(p), ohne)
    } else {
        (None, Vec::new())
    };
    let plan =
        compile_sequencer_render_laenge(stand.as_ref().unwrap_or(dokument), deck, laenge, rate)
            .map_err(|e| e.to_string())?;
    drop(stand);
    wunsch.pruefe(&plan.tracks)?;
    let tracks = plan.tracks.clone();
    let musik = usize::try_from(plan.frames).map_err(|_| "Stemexport ist zu groß")?;
    let tail = wunsch.tail.frames(rate)?;
    let horizont = musik.checked_add(tail).ok_or("Stemexport ist zu groß")?;
    let n = tracks.len();

    // ── Die Abgriffe des einen Laufs ─────────────────────────────────
    // 0: die Referenz — alle Spuren durch den vollen Kanal, also derselbe Mix wie der Beat aus `seqRendern`. Dann je
    // Spur die trockene Projektion (1 + i), je Spur mit Send die volle, der gemeinsame Sendeingang und die Gruppen.
    let mut liste = vec![Abgriff {
        glieder: if im_mixer {
            vec![(n + MIX_RUECKWEGE, 1.0)]
        } else {
            (0..n).map(|i| (i, 1.0)).collect()
        },
        trocken: false,
    }];
    for i in 0..n {
        liste.push(Abgriff {
            glieder: vec![(i, 1.0)],
            trocken: !im_mixer,
        });
    }
    let mut rueckweg_abgriff = [None; MIX_RUECKWEGE];
    if im_mixer {
        let klingt = plan
            .busse
            .as_ref()
            .ok_or("Der Plan trägt keinen Mixer")?
            .rueckwege();
        for (k, platz) in rueckweg_abgriff.iter_mut().enumerate() {
            if klingt[k] {
                *platz = Some(liste.len());
                liste.push(Abgriff {
                    glieder: vec![(n + k, 1.0)],
                    trocken: false,
                });
            }
        }
    }
    let mut nass_von = vec![None; n];
    for (i, track) in tracks.iter().enumerate() {
        if hat_kanalreturn(track, wunsch.abgriff) {
            nass_von[i] = Some(liste.len());
            liste.push(Abgriff {
                glieder: vec![(i, 1.0)],
                trocken: false,
            });
        }
    }
    let gemeinsam = gemeinsamer_effekt(dokument, wunsch.abgriff);
    let mut gemeinsam_abgriff = None;
    if let Some(effect) = gemeinsam {
        if effect.kind.ist_vollsignal_insert() {
            return Err("Gemeinsamer Sequenzer-Return unterstützt Echo und Hall".into());
        }
        gemeinsam_abgriff = Some(liste.len());
        // Ein gemeinsamer Return erhält nur die ausdrücklich ausgewählten Sends.
        liste.push(Abgriff {
            glieder: tracks
                .iter()
                .enumerate()
                .filter(|(_, t)| {
                    wunsch
                        .send_spuren
                        .as_ref()
                        .is_none_or(|ids| ids.contains(&t.id))
                })
                .map(|(i, t)| (i, t.channel.effect_send as f32))
                .collect(),
            trocken: false,
        });
    }
    let mut gruppen_abgriff = Vec::new();
    for group in &wunsch.gruppen {
        gruppen_abgriff.push(liste.len());
        let mut glieder: Vec<_> = tracks
            .iter()
            .enumerate()
            .filter(|(_, t)| group.spuren.contains(&t.id))
            .map(|(i, _)| (i, 1.0))
            .collect();
        glieder.sort_by_key(|(i, _)| *i);
        liste.push(Abgriff {
            glieder,
            trocken: !im_mixer,
        });
    }
    let abgriffe = liste.len();

    // ── Die Dateien, alle vor dem Render ──────────────────────────────
    std::fs::create_dir_all(ordner).map_err(|e| e.to_string())?;
    let prefix = crate::schnitt::sicherer_name(name);
    let ziel = |suffix: &str| ordner.join(format!("{prefix}-{suffix}.wav"));
    let mut dateien: Vec<StemDatei> = Vec::new();
    let neue = |ziel: PathBuf,
                art: &'static str,
                name: String,
                spuren: Vec<ObjectId>,
                summe: bool,
                herkunft: Option<Herkunft>| StemDatei {
        ziel,
        temp: PathBuf::new(),
        art,
        name,
        spuren,
        summe,
        herkunft,
        schreiber: None,
        puffer: Vec::with_capacity(SCHREIBPUFFER_FRAMES * 2),
        spitze: 0.0,
        pruefung: None,
    };
    let mut routing = Vec::new();
    for (index, track) in tracks.iter().enumerate() {
        let ids = vec![track.id.clone()];
        if wunsch.einzelspuren {
            dateien.push(neue(
                ziel(&format!("spur-{:02}", index + 1)),
                "spur",
                track.name.clone(),
                ids.clone(),
                true,
                Some(Herkunft::Abgriff(1 + index)),
            ));
        }
        if let Some(nass) = nass_von[index] {
            dateien.push(neue(
                ziel(&format!("return-{:02}", index + 1)),
                "kanalReturn",
                format!("{} · Senddifferenz", track.name),
                ids,
                true,
                Some(Herkunft::Return {
                    nass,
                    trocken: 1 + index,
                }),
            ));
        }
        routing.push(json!({"spur":track.id,"name":track.name,"kanal":track.channel,
            "gemeinsamerSend": if wunsch.send_spuren.as_ref().is_none_or(|ids| ids.contains(&track.id)) { track.channel.effect_send } else { 0.0 }}));
    }
    for ((endung, name), abgriff) in MIXER_RUECKWEGE.iter().zip(rueckweg_abgriff) {
        if let Some(k) = abgriff {
            dateien.push(neue(
                ziel(endung),
                "mixerReturn",
                (*name).into(),
                Vec::new(),
                true,
                Some(Herkunft::Abgriff(k)),
            ));
        }
    }
    if let Some(k) = gemeinsam_abgriff {
        dateien.push(neue(
            ziel("return-gemeinsam"),
            "gemeinsamerReturn",
            "Sequenzer-Return".into(),
            wunsch
                .send_spuren
                .clone()
                .unwrap_or_else(|| tracks.iter().map(|t| t.id.clone()).collect()),
            false,
            Some(Herkunft::Gemeinsam(k)),
        ));
    }
    for (index, group) in wunsch.gruppen.iter().enumerate() {
        dateien.push(neue(
            ziel(&format!("gruppe-{:02}", index + 1)),
            "gruppe",
            group.name.clone(),
            group.spuren.clone(),
            !wunsch.einzelspuren,
            Some(Herkunft::Abgriff(gruppen_abgriff[index])),
        ));
    }
    let reference_path = ziel("referenz");
    dateien.push(neue(
        reference_path.clone(),
        "referenz",
        "Referenz vor Master".into(),
        Vec::new(),
        false,
        Some(Herkunft::Abgriff(0)),
    ));
    if wunsch.master {
        dateien.push(neue(
            ziel("master"),
            "master",
            "Mix mit Projektmaster".into(),
            Vec::new(),
            false,
            None,
        ));
    }
    let main_path = if wunsch.master {
        ziel("master")
    } else {
        reference_path.clone()
    };
    let snapshot_path = ordner.join(format!("{prefix}.stems.projekt.json"));
    let manifest_path = ordner.join(format!("{prefix}.stems.json"));
    let familie_path = crate::schnitt::exportfamilie::manifest_pfad(&main_path);
    // Alle Ziele vorab: Ein Konflikt fällt vor dem Render auf, nicht nach ihm.
    let mut alle: Vec<PathBuf> = dateien.iter().map(|d| d.ziel.clone()).collect();
    alle.extend([snapshot_path.clone(), manifest_path.clone()]);
    if wunsch.familie {
        alle.push(familie_path.clone());
    }
    paket.pruefe_ziele_vorab(&alle).map_err(|e| e.to_string())?;
    // Platz für alle Dateien, den Referenzstrom des Masters und die Belege.
    let je_datei = (horizont as u64).saturating_mul(8).saturating_add(64);
    let platz = je_datei
        .saturating_mul(dateien.len() as u64)
        .saturating_add(if wunsch.master {
            je_datei.saturating_mul(2)
        } else {
            0
        })
        .saturating_add(16 * 1024 * 1024);
    crate::schnitt::pruefe_stream_platz(ordner, platz).map_err(|e| e.to_string())?;
    for d in &mut dateien {
        d.temp = paket.vorbereiten(&d.ziel).map_err(|e| e.to_string())?;
        d.schreiber =
            Some(crate::aufnahme::WavSchreiber::neu(&d.temp, rate, 2).map_err(|e| e.to_string())?);
    }

    // ── Der gemeinsame Return: ein eigener Kanal mit dem Effekt ──────
    let mut gemeinsam_fx = match gemeinsam {
        Some(effect) => {
            let mut channel = crate::projekt::ChannelSettings::default();
            let mut effect = effect.clone();
            if effect.kind == crate::projekt::EffectKind::Echo {
                effect.length = f64::from(crate::audio::dsp_rueckkopplung_aus_nachhall(
                    crate::audio::dsp_sekunden_aus_beats(
                        dokument_tempo(dokument, deck)?,
                        effect.beats,
                    ),
                    effect.length,
                ));
            }
            channel.effects.push(effect);
            Some(crate::audio::arrangementkanal::KanonischerKanal::neu(
                &channel,
                rate,
                dokument_tempo(dokument, deck)?,
            )?)
        }
        None => None,
    };

    // ── Der eine Lauf ────────────────────────────────────────────────
    let schwelle = wunsch.tail.schwelle();
    let mut letzter_laut = 0usize;
    let mut geschrieben = 0usize;
    let mut max_error = 0.0f64;
    let mut peak = 0.0f64;
    let mut referenzstrom = if wunsch.master {
        Some(crate::schnitt::stream_pcm::PcmSpool::neu(ordner).map_err(|e| e.to_string())?)
    } else {
        None
    };
    // Wo der Ausklang laut ist, zählt auch für Projektionen, die keine Datei werden (trockene
    // Spuren ohne Einzelspuren) — eine Regel über alle gerechneten Projektionen.
    let ungeschrieben: Vec<usize> = if wunsch.einzelspuren {
        Vec::new()
    } else {
        (1..=n).collect()
    };
    let gesamt = horizont as u64;
    fortschritt(0.3, 0, gesamt);
    rendere_abgriffe_stream(
        plan,
        samples,
        liste,
        wunsch.abgriff.ort(),
        tail,
        abbruch,
        &mut |block| {
            let frames = block[0].len() / 2;
            if let Some(strom) = referenzstrom.as_mut() {
                strom.schreibe(&block[0]).map_err(|e| e.to_string())?;
            }
            for f in 0..frames {
                let wert = |k: usize| (block[k][2 * f], block[k][2 * f + 1]);
                let mut summe = (0.0f64, 0.0f64);
                for d in &mut dateien {
                    let Some(herkunft) = d.herkunft else {
                        continue;
                    };
                    let (l, r) = match herkunft {
                        Herkunft::Abgriff(k) => wert(k),
                        Herkunft::Return { nass, trocken } => {
                            let (a, b) = (wert(nass), wert(trocken));
                            (a.0 - b.0, a.1 - b.1)
                        }
                        Herkunft::Gemeinsam(k) => {
                            let x = wert(k);
                            let nass = gemeinsam_fx
                                .as_mut()
                                .map_or((0.0, 0.0), |fx| fx.schritt(x.0, x.1));
                            (nass.0 - x.0, nass.1 - x.1)
                        }
                    };
                    d.frame(l, r)?;
                    if d.summe {
                        summe.0 += f64::from(l);
                        summe.1 += f64::from(r);
                    }
                    if schwelle.is_some_and(|s| l.abs().max(r.abs()) >= s) {
                        letzter_laut = geschrieben + f + 1;
                    }
                }
                for &k in &ungeschrieben {
                    let (l, r) = wert(k);
                    if schwelle.is_some_and(|s| l.abs().max(r.abs()) >= s) {
                        letzter_laut = geschrieben + f + 1;
                    }
                }
                // Die Summenprüfung, Block für Block: Summanden gegen die Referenz.
                let (a, b) = wert(0);
                for (referenz, s) in [(a, summe.0), (b, summe.1)] {
                    if !referenz.is_finite() || !s.is_finite() {
                        return Err("Summenprüfung fand nicht endliche Samples".into());
                    }
                    max_error = max_error.max((f64::from(referenz) - s).abs());
                    peak = peak.max(f64::from(referenz).abs());
                }
            }
            geschrieben += frames;
            fortschritt(
                0.3 + 0.5 * (geschrieben as f32 / gesamt.max(1) as f32).min(1.0),
                geschrieben as u64,
                gesamt,
            );
            Ok(())
        },
    )?;
    if geschrieben != horizont {
        return Err(format!(
            "Stemexport unvollständig: {geschrieben} statt {horizont} Frames"
        ));
    }
    let tolerance = 1e-6 + peak * 1e-5;
    if max_error > tolerance {
        return Err(format!(
            "Stem-Summenprüfung fehlgeschlagen: {max_error} > {tolerance}"
        ));
    }
    for d in &mut dateien {
        d.schreibe_puffer()?;
    }

    // ── Der Master, einmal auf der Referenz ─────────────────────────
    let master = if let Some(mut strom) = referenzstrom.take() {
        let snapshot = crate::audio::masterauftrag::MasterSchnappschuss::aus_projekt(
            dokument,
            ObjectId("stem-master".into()),
            "Stem-Master".into(),
            dokument_tempo(dokument, deck)?,
        )?;
        let mut gemastert = crate::audio::mastermix::rendere_stream(
            &mut strom,
            rate,
            &snapshot.mastermix()?,
            abbruch,
        )
        .map_err(|e| match e {
            SchnittFehler::Abgebrochen => "Stem-Master abgebrochen".to_string(),
            anders => anders.to_string(),
        })?;
        drop(strom);
        let datei = dateien
            .iter_mut()
            .find(|d| d.art == "master")
            .ok_or("Masterdatei fehlt")?;
        // Derselbe deklarierte Tailhorizont gilt auch für den gemeinsamen Master.
        let mut block = vec![0.0f32; SCHREIBPUFFER_FRAMES * 2];
        let mut frame = 0usize;
        while frame < horizont {
            if abbruch() {
                return Err("Stemexport abgebrochen".into());
            }
            let n = (horizont - frame).min(SCHREIBPUFFER_FRAMES);
            let vorhanden = (gemastert.frames() as usize).saturating_sub(frame).min(n);
            block[..n * 2].fill(0.0);
            if vorhanden > 0 {
                gemastert
                    .lies(frame as u64, &mut block[..vorhanden * 2])
                    .map_err(|e| e.to_string())?;
            }
            for (i, f) in block[..n * 2].as_chunks::<2>().0.iter().enumerate() {
                datei.frame(f[0], f[1])?;
                if schwelle.is_some_and(|s| f[0].abs().max(f[1].abs()) >= s) {
                    letzter_laut = letzter_laut.max(frame + i + 1);
                }
            }
            frame += n;
        }
        datei.schreibe_puffer()?;
        Some(snapshot)
    } else {
        None
    };
    for d in &mut dateien {
        if let Some(mut s) = d.schreiber.take() {
            s.sichere().map_err(|e| e.to_string())?;
        }
    }
    let keep = match schwelle {
        Some(_) => letzter_laut.max(musik),
        None => horizont,
    }
    .min(horizont);
    for d in &dateien {
        if abbruch() {
            return Err("Stemexport abgebrochen".into());
        }
        kuerze(&d.temp, keep)?;
    }
    // ── Dieselbe Endprüfung wie der Schnittexport
    let dauer_s = keep as f64 / f64::from(rate);
    let anzahl = dateien.len();
    for (i, d) in dateien.iter_mut().enumerate() {
        d.pruefung = Some(
            paket
                .pruefe_ziel(&d.ziel, dauer_s, rate, 2, abbruch)
                .map_err(|e| e.to_string())?,
        );
        fortschritt(0.8 + 0.12 * (i + 1) as f32 / anzahl as f32, gesamt, gesamt);
    }
    // Kein zweiter vollständiger JSON-Objektbaum im Ereignis: große Projekte
    // bleiben als kanonische Belegdatei neben dem Manifest erhalten.
    let snapshot_temp = paket
        .vorbereiten(&snapshot_path)
        .map_err(|e| e.to_string())?;
    let hash = {
        let mut snapshot = SnapshotSchreiber {
            writer: std::io::BufWriter::with_capacity(
                64 * 1024,
                std::fs::File::create(snapshot_temp).map_err(|e| e.to_string())?,
            ),
            hash: crate::ressourcen::inhaltshash::Inhaltshash::neu(),
            abbruch: &mut *abbruch,
        };
        serde_json::to_writer(&mut snapshot, dokument).map_err(|e| e.to_string())?;
        snapshot.flush().map_err(|e| e.to_string())?;
        snapshot
            .writer
            .get_ref()
            .sync_all()
            .map_err(|e| e.to_string())?;
        snapshot.hash.fertig()
    };
    let main = dateien
        .iter()
        .find(|d| d.ziel == main_path)
        .ok_or("Hauptdatei fehlt")?;
    let familie = if wunsch.familie {
        let pruefung = main.pruefung.as_ref().ok_or("Hauptdatei ungeprüft")?;
        let herkunft = kontext.map(|mut k| {
            k.datei = Some(main_path.clone());
            crate::ressourcen::renderherkunft::Renderherkunft {
                kontext: Some(k),
                ..Default::default()
            }
        });
        Some(
            paket
                .lege_familie_an(&main_path, pruefung, herkunft)
                .map_err(|e| e.to_string())?,
        )
    } else {
        None
    };
    let manifest = json!({
        "version":1,"manifestPfad":manifest_path,"projektId":dokument.id,"revision":dokument.edit_revision,
        "snapshotHash":{"algorithmus":"hades-inhaltshash-128","wert":format!("{hash:032x}"),"kryptographisch":false},
        "snapshot":{"pfad":snapshot_path,"projektId":dokument.id,"revision":dokument.edit_revision},"wahl":wunsch,"startFrame":0,"musikFrames":musik,"tailFrames":keep-musik,"frames":keep,
        "abtastrate":rate,"kanaele":2,"format":"wav-float32","normalisierung":false,
        "routing":routing,"gemeinsamerEffekt":dokument.mixer.sequencer_effect,"master":master,
        "einlauf":{"abgriffe":abgriffe,"verfahren":"ein Render, alle Projektionen als Abgriffe"},
        "familie":familie,
        "signalfluss":if im_mixer {
            "Instrument → Spurkanal → Fader → Breite, Pan, Pumpen und Zugpegel des Mixers → Grundpegel 0,8; Effektpaar, Raum, Echo und Glanz als eigene Dateien → Referenz (= Beat aus seqRendern ohne Summenkette und Clubfilter) → optional Projektmaster"
        } else {
            "Instrument → Spurkanal → Fader/Balance → Referenz (= Beat aus seqRendern vor den Sequenzer-Bussen: ohne Effektpaar, Mix und Grundpegel 0,8) → optional Projektmaster"
        },
        "ohne":ohne,
        "returnRegel":if im_mixer {
            "Echo und Hall eines Spurkanals bleiben in der Datei seiner Spur. Effektpaar, Raum, Echo und Glanz stehen einzeln hinter Weichen, Return-Hochpass und Pumpen der Räume; eine Datei gibt es nur, wenn eine Spur dorthin sendet."
        } else { "Kanalreturn = vollständiger Kanal minus Kanal ohne additive Echo/Hall-Sends, inklusive nachfolgender Inserts. Der gemeinsame Return (Sequenzer-Effekt) ist ausschließlich wet und NICHT Teil der Referenz: Der Beat aus seqRendern kennt ihn nicht; wer ihn dazumischt, hört den gemeinsamen Effekt. Gruppen addieren trockene Spuren am gewählten Abgriff, ohne zusätzliche Gruppeneffekte."
        },
        "summenpruefung":{"bestanden":true,"maxAbweichung":max_error,"toleranz":tolerance,"formel":"Dateien mit summand=true addieren ergibt die Referenz; Referenz, Master und gemeinsamer Return zählen nicht mit. Gemeinsamer nichtlinearer Master ist nur auf dem Gesamtmix; keine Zusicherung Summe=Master.","referenz":"vorMaster","blockweise":true},
        "tailAmLimit":tail > 0 && keep == horizont,
        "dateien":dateien.iter().map(|f| json!({"pfad":f.ziel,"name":f.name,"art":f.art,"spuren":f.spuren,"summand":f.summe,"startFrame":0,"musikFrames":musik,"tailFrames":keep-musik,"frames":keep,"spitze":f.spitze,"endpruefung":f.pruefung})).collect::<Vec<_>>()
    });
    let temp = paket
        .vorbereiten(&manifest_path)
        .map_err(|e| e.to_string())?;
    std::fs::write(
        temp,
        serde_json::to_vec_pretty(&manifest).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    fortschritt(0.95, gesamt, gesamt);
    if let Err(e) = paket.veroeffentliche(abbruch) {
        if matches!(e, SchnittFehler::Bereinigung { .. }) {
            bereinigung(e.to_string());
        }
        return Err(e.to_string());
    }
    let spitze = main.spitze;
    let pruefung = main.pruefung.clone();
    Ok(StemErgebnis {
        pfad: main_path,
        manifest,
        dauer_s,
        spitze,
        pruefung,
        familie,
    })
}

fn dokument_tempo(dokument: &Project, deck: Option<u8>) -> Result<f64, String> {
    crate::projekt::planung::sequenz_mass(dokument, deck)
        .map(|m| m.tempo_bpm)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::Stimme;
    use crate::audio::mustervorhoeren::{StemSignal, rendere_stem};
    use crate::commands::Seqadresse;

    #[test]
    fn die_stems_lassen_die_clubfilterfahrt_weg() {
        use crate::projekt::{
            AutomationLane, AutomationMode, AutomationPoint, MusicalTime, ObjectId,
        };
        let mut p = projekt();
        let sequenzer = p.global_sequencer.as_ref().unwrap();
        let (sequenzer, spur) = (sequenzer.id.clone(), sequenzer.track_ids[0].clone());
        for (id, ziel, regler) in [
            ("club", &sequenzer, "clubfilter.position"),
            ("pegel", &spur, "linearGain"),
        ] {
            p.automation.push(AutomationLane {
                id: ObjectId(id.into()),
                target_id: ziel.clone(),
                effect_id: None,
                parameter: regler.into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: vec![AutomationPoint {
                    id: ObjectId(format!("{id}:0")),
                    at: MusicalTime::ZERO,
                    value: 0.5,
                    curve: "linear".into(),
                }],
                rhythmus: None,
            });
        }
        let (ohne, genannt) = ohne_summenwege(&p, None);
        assert_eq!(genannt, ["clubfilter"]);
        for (vorher, nachher) in p.automation.iter().zip(&ohne.automation) {
            assert_eq!(
                nachher.enabled,
                vorher.enabled && vorher.id.0 != "club",
                "{:?}",
                vorher.id
            );
        }
        for bahn in p.automation.iter_mut().filter(|b| b.id.0 == "club") {
            bahn.enabled = false;
        }
        assert!(ohne_summenwege(&p, None).1.is_empty(), "Kontrolle");
    }

    #[test]
    fn die_stems_lassen_die_fahrt_im_stueck_weg() {
        use crate::projekt::{ChainSweep, ChainSweepPoint, MusicalTime, PatternRepeat};
        let mut p = projekt();
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        let mut glied = PatternRepeat::new(state.playing_pattern_id.clone(), 2);
        glied.name = Some("Aufbau".into());
        glied.sweeps = vec![ChainSweep {
            parameter: "clubfilter.position".into(),
            points: vec![ChainSweepPoint {
                at: MusicalTime::ZERO,
                value: -0.5,
                curve: "linear".into(),
            }],
        }];
        (state.chain, state.chain_enabled) = (vec![glied], true);
        let (ohne, genannt) = ohne_summenwege(&p, None);
        assert_eq!(genannt, ["clubfilter"]);
        let glied = &ohne.global_sequencer.as_ref().unwrap().state.chain[0];
        assert!(glied.sweeps.is_empty());
        assert_eq!(
            glied.name.as_deref(),
            Some("Aufbau"),
            "sonst bleibt der Teil"
        );
        p.global_sequencer.as_mut().unwrap().state.chain_enabled = false;
        assert!(ohne_summenwege(&p, None).1.is_empty(), "Kontrolle");
    }

    fn projekt() -> Project {
        let state =
            super::super::state::AppState::mit_audio("127.0.0.1:7857", None, None, true).unwrap();
        let seq = state.seq(Seqadresse::Global);
        seq.setze_seq_bpm(120.0);
        seq.setze_seq_schritt(Stimme::Kick, 0, true);
        seq.setze_seq_schritt(Stimme::Snare, 15, true);
        seq.setze_seq_schritt(Stimme::Bass, 2, true);
        let mut p = super::super::seq_projekt::projekt_aus_spiegel(
            &state,
            Seqadresse::Global,
            "Stemprobe",
            "stemprobe",
        )
        .unwrap();
        p.mixer.sequencer_effect = None;
        for t in &mut p.tracks {
            t.channel.effect_send = 0.0;
            t.channel.effects.clear();
        }
        p
    }
    fn plan(p: &Project) -> PatternPreviewPlan {
        compile_sequencer_render_laenge(p, None, Renderlaenge::Durchlaeufe(1), 48_000).unwrap()
    }
    fn wunsch() -> StemWunsch {
        serde_json::from_value(json!({"tail":{"art":"fest","sekunden":0.75}})).unwrap()
    }
    fn wav(pfad: &Path) -> Vec<f32> {
        let bytes = std::fs::read(pfad).unwrap();
        assert_eq!(&bytes[..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes(bytes[40..44].try_into().unwrap()) as usize + 44,
            bytes.len()
        );
        bytes[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|x| f32::from_le_bytes(*x))
            .collect()
    }
    fn laufe(
        o: &Path,
        p: &Project,
        w: &StemWunsch,
        ersetzen: bool,
        abbruch: &mut dyn FnMut() -> bool,
        fortschritt: &mut Stemfortschritt<'_>,
    ) -> (ExportDateien, Result<StemErgebnis, String>) {
        let mut paket = ExportDateien::mit_ersatz(ersetzen);
        let r = exportiere_in(
            &mut paket,
            o,
            Auftrag {
                dokument: p,
                deck: None,
                laenge: Renderlaenge::Durchlaeufe(1),
                wunsch: w,
                samples: &[],
                name: "probe",
                kontext: None,
            },
            abbruch,
            fortschritt,
            &mut |_| {},
        );
        (paket, r)
    }

    #[test]
    fn tail_sucht_hinter_stiller_pause_und_behaelt_die_musiklaenge() {
        let regel = TailRegel::Schwellwert {
            dbfs: -60.0,
            max_sekunden: 10.0,
        };
        let mut pcm = vec![0.0; 120];
        pcm[90] = 0.5;
        assert_eq!(
            regel.behalten(&pcm, 20),
            46,
            "spätes Echo nach stiller Lücke"
        );
        assert_eq!(regel.behalten(&[0.0; 120], 20), 20);
        assert_eq!(TailRegel::Abschneiden.frames(48_000).unwrap(), 0);
        assert!(
            TailRegel::Fest { sekunden: f64::NAN }
                .frames(48_000)
                .is_err()
        );
        assert!(TailRegel::Fest { sekunden: 10.1 }.frames(48_000).is_err());
        assert!(
            TailRegel::Schwellwert {
                dbfs: -10.0,
                max_sekunden: 1.0
            }
            .frames(48_000)
            .is_err()
        );
    }

    #[test]
    fn gruppen_sind_eindeutig_und_ersetzen_einzelspuren_nur_als_partition() {
        let p = projekt();
        let tracks = plan(&p).tracks;
        let ids = tracks.iter().map(|t| t.id.clone()).collect::<Vec<_>>();
        let mut w = wunsch();
        w.einzelspuren = false;
        assert!(w.pruefe(&tracks).is_err());
        w.gruppen.push(StemGruppe {
            name: "Alles".into(),
            spuren: ids.clone(),
        });
        assert!(w.pruefe(&tracks).is_ok());
        w.gruppen.push(StemGruppe {
            name: "Doppelt".into(),
            spuren: vec![ids[0].clone()],
        });
        assert!(w.pruefe(&tracks).is_err());
        w.gruppen.pop();
        w.send_spuren = Some(vec![ObjectId("fremd".into())]);
        assert!(w.pruefe(&tracks).is_err());
        assert!(serde_json::from_value::<StemWunsch>(json!({"abgriff":"unbekannt"})).is_err());
        assert!(
            serde_json::from_value::<StemWunsch>(
                json!({"tail":{"art":"fest","sekunden":1,"fremd":1}})
            )
            .is_err()
        );
        // `familie` ist per Vorgabe aus.
        assert!(!wunsch().familie);
        assert!(
            serde_json::from_value::<StemWunsch>(json!({"familie":true}))
                .unwrap()
                .familie
        );
    }

    /// Vor dem Fader ignoriert der Abgriff den Spurfader — und das prüft der Test an einem
    /// klingenden Stem (eine stille Datei bestünde den Vergleich auch). Der Instrumentabgriff ist
    /// vor und nach der Faderänderung bitgleich; nach dem Kanal wirkt der Fader.
    #[test]
    fn abgriff_vor_fader_und_instrument_ignoriert_den_spurfader() {
        let mut p = projekt();
        let ids = plan(&p)
            .tracks
            .iter()
            .map(|t| t.id.clone())
            .collect::<Vec<_>>();
        let signal = |abgriff| StemSignal {
            tracks: None,
            before_channel: abgriff == SignalAbgriff::Instrument,
            before_fader: abgriff == SignalAbgriff::VorFader,
            dry: true,
            send_mix: false,
            tail_frames: 0,
        };
        let rendern = |p: &Project, abgriff| {
            rendere_stem(plan(p), &[], &signal(abgriff), &mut || false).unwrap()
        };
        let before = rendern(&p, SignalAbgriff::VorFader);
        let instrument_vorher = rendern(&p, SignalAbgriff::Instrument);
        let post_vorher = rendern(&p, SignalAbgriff::NachKanal);
        assert!(
            before.iter().any(|x| x.abs() > 1e-3),
            "Kontrolle: der Stem klingt"
        );
        for t in &mut p.tracks {
            if ids.contains(&t.id) {
                t.channel.gain_db = -18.0;
                t.channel.pan = 0.5;
            }
        }
        let after = rendern(&p, SignalAbgriff::VorFader);
        assert_eq!(before, after);
        let instrument = rendern(&p, SignalAbgriff::Instrument);
        assert_eq!(
            instrument_vorher
                .iter()
                .map(|x| x.to_bits())
                .collect::<Vec<_>>(),
            instrument.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            "Instrument ignoriert den Fader, Bit für Bit"
        );
        let post = rendern(&p, SignalAbgriff::NachKanal);
        assert!(
            post.iter()
                .zip(&post_vorher)
                .any(|(a, b)| (a - b).abs() > 0.001),
            "nach dem Kanal wirkt der Fader"
        );
        assert!(
            post.iter()
                .zip(&instrument)
                .any(|(a, b)| (a - b).abs() > 0.001)
        );
    }

    /// Jede Datei trägt ihre Endprüfung.
    #[test]
    fn ablaeufe_13_14_25_echte_dateien_teilen_ursprung_und_rekonstruieren_echo() {
        let o = crate::testordner::Testordner::neu("stems-ursprung-summe-echo");
        let mut p = projekt();
        let tracks = plan(&p).tracks;
        let lead = p.global_sequencer.as_ref().unwrap().track_ids[1].clone();
        p.tracks
            .iter_mut()
            .find(|t| t.id == lead)
            .unwrap()
            .channel
            .effect_send = 0.5;
        p.mixer.sequencer_effect = Some(crate::projekt::Effect {
            id: ObjectId("stem-echo".into()),
            kind: crate::projekt::EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 0.5,
            length: 0.8,
            damping: 0.2,
            parameters: crate::projekt::Parameters::new(),
        });
        let bass_id = p.global_sequencer.as_ref().unwrap().track_ids[3].clone();
        let bass = p.tracks.iter_mut().find(|t| t.id == bass_id).unwrap();
        bass.channel.effect_send = 0.4;
        let mut local = p.mixer.sequencer_effect.as_ref().unwrap().clone();
        local.id = ObjectId("stem-kanalecho".into());
        local.length = 0.3; // Kanonischer Kanalvertrag: Rückkopplung.
        bass.channel.effects.push(local.clone());
        local.id = ObjectId("stem-hall-dahinter".into());
        local.kind = crate::projekt::EffectKind::Hall;
        bass.channel.effects.push(local);
        let mut w = wunsch();
        w.send_spuren = Some(vec![lead]);
        w.master = true;
        w.familie = true;
        w.gruppen = vec![StemGruppe {
            name: "Alle Instrumente".into(),
            spuren: tracks.iter().map(|t| t.id.clone()).collect(),
        }];
        let (_paket, result) = laufe(&o, &p, &w, false, &mut || false, &mut |_, _, _| {});
        let m = result.unwrap().manifest;
        let n = m["frames"].as_u64().unwrap() as usize;
        let musik = m["musikFrames"].as_u64().unwrap() as usize;
        assert_eq!(n, musik + 36_000);
        let mut sum = vec![0.0f64; n * 2];
        let mut reference = None;
        let mut gemeinsam = None;
        for file in m["dateien"].as_array().unwrap() {
            assert_eq!(file["startFrame"], 0);
            assert_eq!(file["musikFrames"], musik);
            assert_eq!(file["frames"], n);
            assert_eq!(file["endpruefung"]["frames"], n, "geprüft");
            let pcm = wav(Path::new(file["pfad"].as_str().unwrap()));
            assert_eq!(pcm.len(), n * 2);
            if file["summand"] == true {
                for (s, x) in sum.iter_mut().zip(&pcm) {
                    *s += f64::from(*x);
                }
            }
            if file["art"] == "referenz" {
                reference = Some(pcm.clone());
            }
            if file["art"] == "gemeinsamerReturn" {
                assert_eq!(file["summand"], false, "nicht Teil der Referenz");
                assert!(
                    pcm[musik * 2..].iter().any(|x| x.abs() > 0.0001),
                    "Echo nach letzter Note erhalten"
                );
                gemeinsam = Some(pcm);
            }
        }
        assert!(gemeinsam.is_some());
        let reference = reference.unwrap();
        // Die Toleranz kommt aus dem Test, nicht aus dem Manifest des Prüflings.
        let peak = reference
            .iter()
            .map(|x| f64::from(x.abs()))
            .fold(0.0, f64::max);
        let toleranz = 1e-6 + peak * 1e-5;
        let error = reference
            .iter()
            .zip(&sum)
            .map(|(r, s)| (f64::from(*r) - s).abs())
            .fold(0.0f64, f64::max);
        assert!(error <= toleranz, "{error} > {toleranz}");
        sum[20_000] += 0.01;
        assert!(
            reference
                .iter()
                .zip(&sum)
                .any(|(r, s)| (f64::from(*r) - s).abs() > 0.001),
            "Kontrolle erkennt falschen Stempegel"
        );
        // Die Referenz ist der Beat aus `seqRendern` (bis auf die Länge) — mit dem gemeinsamen Effekt im
        // Projekt, den der Beat nicht kennt. Verglichen wird darum der Beat vor den Bussen: derselbe Plan ohne
        // sie.
        let beat = {
            let mut vor_den_bussen = plan(&p);
            vor_den_bussen.busse = None;
            crate::audio::mustervorhoeren::rendere_roh(vor_den_bussen, &[], &mut || false).unwrap()
        };
        let gemeinsame_laenge = beat.len().min(reference.len());
        assert!(gemeinsame_laenge >= musik * 2);
        assert_eq!(
            beat[..gemeinsame_laenge]
                .iter()
                .map(|x| x.to_bits())
                .collect::<Vec<_>>(),
            reference[..gemeinsame_laenge]
                .iter()
                .map(|x| x.to_bits())
                .collect::<Vec<_>>(),
            "Referenz = Beat"
        );
        assert!(m["master"].is_object());
        // Familie auf Wunsch neben der Hauptdatei (Master).
        assert!(m["familie"].is_string());
        assert!(
            crate::schnitt::exportfamilie::manifest_pfad(&o.join("probe-master.wav")).is_file()
        );
        assert!(
            std::fs::read_dir(&o).unwrap().all(|e| !e
                .unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with('.'))
        );
    }

    /// Ohne gemeinsamen Effekt: Referenz bitgleich mit `rendere_roh` (bis auf die Länge).
    #[test]
    fn referenz_ist_der_beat_ohne_gemeinsamen_effekt() {
        let o = crate::testordner::Testordner::neu("stems-referenz-beat");
        let p = projekt();
        let (_paket, result) = laufe(&o, &p, &wunsch(), false, &mut || false, &mut |_, _, _| {});
        let m = result.unwrap().manifest;
        let reference = wav(&o.join("probe-referenz.wav"));
        // Verglichen wird darum der Beat vor den Bussen: derselbe Plan ohne sie.
        let beat = {
            let mut vor_den_bussen = plan(&p);
            vor_den_bussen.busse = None;
            crate::audio::mustervorhoeren::rendere_roh(vor_den_bussen, &[], &mut || false).unwrap()
        };
        let n = beat.len().min(reference.len());
        assert!(n >= m["musikFrames"].as_u64().unwrap() as usize * 2);
        assert_eq!(
            beat[..n].iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            reference[..n]
                .iter()
                .map(|x| x.to_bits())
                .collect::<Vec<_>>()
        );
        assert!(reference.iter().any(|x| x.abs() > 0.01), "Kontrolle: Ton");
        // Ohne Wunsch keine Familie.
        assert!(m["familie"].is_null());
        assert!(
            !crate::schnitt::exportfamilie::manifest_pfad(&o.join("probe-referenz.wav")).exists()
        );
    }

    /// Der Bass trägt dafür alles, was der Mixer kann: Fader, Breite, Pumpen und drei Sends.
    #[test]
    fn wie_im_mixer_ergeben_die_dateien_den_beat() {
        use crate::projekt::seqmix::{SeqMix, SeqMixSpur};
        let o = crate::testordner::Testordner::neu("stems-wie-im-mixer");
        let mut p = projekt();
        let ids = p.global_sequencer.as_ref().unwrap().track_ids.clone();
        let (kick, snare, bass) = (&ids[0], &ids[1], &ids[3]);
        p.tracks
            .iter_mut()
            .find(|t| t.id == *bass)
            .unwrap()
            .channel
            .effect_send = 0.5;
        let mut mix = SeqMix {
            duck_quelle: Some(kick.clone()),
            duck_return_db: 6.0,
            spuren: std::collections::BTreeMap::from([
                (
                    snare.0.clone(),
                    SeqMixSpur {
                        breite: 1.6,
                        ..SeqMixSpur::default()
                    },
                ),
                (
                    bass.0.clone(),
                    SeqMixSpur {
                        raum: 0.6,
                        delay: 0.5,
                        duck_db: 12.0,
                        duck_laenge: 2.0,
                        breite: 0.0,
                        pegel_db: -12.0,
                        ..SeqMixSpur::default()
                    },
                ),
            ]),
            ..SeqMix::default()
        };
        p.global_sequencer.as_mut().unwrap().state.mix = Some(mix.clone());
        let beat =
            crate::audio::mustervorhoeren::rendere_roh(plan(&p), &[], &mut || false).unwrap();
        // Summenkette und Clubfilter rechnen über die ganze Summe: In den Dateien fehlen sie, und das Manifest sagt es.
        mix.summe.aktiv = true;
        mix.regler.insert("clubfilter.position".into(), -0.5);
        p.global_sequencer.as_mut().unwrap().state.mix = Some(mix);
        let mut w = wunsch();
        w.abgriff = SignalAbgriff::Mix;
        let (_paket, result) = laufe(&o, &p, &w, false, &mut || false, &mut |_, _, _| {});
        let m = result.unwrap().manifest;
        assert_eq!(m["ohne"], json!(["summenkette", "clubfilter"]));
        let dateien = m["dateien"].as_array().unwrap();
        let rueckwege: Vec<_> = dateien
            .iter()
            .filter(|d| d["art"] == "mixerReturn")
            .map(|d| d["name"].as_str().unwrap())
            .collect();
        assert_eq!(
            rueckwege,
            ["Effekt", "Raum", "Echo"],
            "Glanz bekommt nichts"
        );
        let referenz = wav(&o.join("probe-referenz.wav"));
        let n = beat.len().min(referenz.len());
        assert!(n >= m["musikFrames"].as_u64().unwrap() as usize * 2);
        assert!(beat.iter().any(|x| x.abs() > 0.01), "Kontrolle: Ton");
        for (i, (b, r)) in beat[..n].iter().zip(&referenz).enumerate() {
            assert!((b - r).abs() < 2e-5, "Wert {i}: Beat {b}, Referenz {r}");
        }
        let mut summe = vec![0.0f64; referenz.len()];
        for d in dateien.iter().filter(|d| d["summand"] == true) {
            let ton = wav(Path::new(d["pfad"].as_str().unwrap()));
            assert!(
                d["art"] != "mixerReturn" || ton.iter().any(|x| x.abs() > 1e-4),
                "{} ist still",
                d["name"]
            );
            for (s, x) in summe.iter_mut().zip(&ton) {
                *s += f64::from(*x);
            }
        }
        for (i, (s, r)) in summe.iter().zip(&referenz).enumerate() {
            assert!(
                (s - f64::from(*r)).abs() < 2e-5,
                "Wert {i}: Dateien {s}, Referenz {r}"
            );
        }
    }

    /// Der Abbruch kommt nach dem ersten Fortschritt an (nicht vor jeder Arbeit), in einem
    /// konfliktfreien Ordner: `abgebrochen`, keine Teildatei bleibt. Der Zielkonflikt fällt vor dem
    /// Render auf, und die fremde Datei bleibt unangetastet.
    #[test]
    fn abbruch_und_zielkonflikt_bewahren_fremde_dateien() {
        let p = projekt();
        let w = wunsch();
        // Abbruch mitten im Lauf.
        let leer = crate::testordner::Testordner::neu("stems-abbruch");
        let gestartet = std::cell::Cell::new(false);
        let (paket, result) = laufe(
            &leer,
            &p,
            &w,
            false,
            &mut || gestartet.get(),
            &mut |_, frames, _| {
                if frames > 0 {
                    gestartet.set(true);
                }
            },
        );
        assert!(gestartet.get(), "der Lauf hatte wirklich begonnen");
        let e = result.err().unwrap();
        assert!(e.contains("abgebrochen"), "{e}");
        drop(paket);
        assert_eq!(
            std::fs::read_dir(&leer).unwrap().count(),
            0,
            "keine Teildatei nach dem Abbruch"
        );
        // Zielkonflikt: fällt vor dem Render auf, die Nutzerdatei bleibt.
        let o = crate::testordner::Testordner::neu("stems-abbruch-konflikt");
        let ziel = o.join("probe-spur-01.wav");
        std::fs::write(&ziel, b"Nutzerdatei").unwrap();
        let fortschritt = std::cell::Cell::new(0u64);
        let (paket, result) = laufe(&o, &p, &w, false, &mut || false, &mut |_, frames, _| {
            fortschritt.set(frames)
        });
        assert!(result.err().unwrap().contains("existiert bereits"));
        assert_eq!(fortschritt.get(), 0, "G6: kein Frame vor der Zielprüfung");
        drop(paket);
        assert_eq!(std::fs::read(&ziel).unwrap(), b"Nutzerdatei");
        assert_eq!(std::fs::read_dir(&o).unwrap().count(), 1);
    }

    #[test]
    fn budget_haengt_nicht_an_der_dauer() {
        let p = projekt();
        let kurz = plan(&p);
        let lang =
            compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(160), 48_000).unwrap();
        let mut w = wunsch();
        let a = w.arbeitsbytes(&kurz).unwrap();
        let b = w.arbeitsbytes(&lang).unwrap();
        assert!(b - a < 8 * 1024 * 1024, "{a} gegen {b}");
        w.gruppen.push(StemGruppe {
            name: "Alles".into(),
            spuren: kurz.tracks.iter().map(|t| t.id.clone()).collect(),
        });
        let mit_gruppe = w.arbeitsbytes(&kurz).unwrap();
        assert!(mit_gruppe > a && mit_gruppe - a < 1024 * 1024);
    }
}
