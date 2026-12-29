//! Die Abspielliste des Schnitts.
//!
//! Was hier steht: die reine Rechnung, die aus dem Modell der Fläche
//! (Clips in Takten, Spuren mit Pegel und Panorama, Tempo) das macht, was
//! ein Spieler im Audio-Callback braucht: Frames statt Takte, ein fertiger
//! Faktor je Clip und Kanal, die beiden Hüllkanten. Kein Ton, keine Datei,
//! kein Thread — nur Zahlen, und deshalb ohne Engine prüfbar.
//!
//! Warum eine eigene Liste und nicht der Bounce: `schnitt::rendere` dekodiert je
//! Clip inline und mischt sofort in einen Puffer. Ein Spieler, der live über der
//! Fläche läuft, darf im Callback weder dekodieren noch allozieren.

use crate::audio::dsp::{Stufe, kern_fuer, mit_render_lesekopf, reichweite_fest};
#[cfg(test)]
use crate::decode::GeteilterTrack;
use crate::decode::TrackPuffer;
use crate::ressourcen::RessourcenLeihe;
use crate::ressourcen::pcm_stream::{PCM_BLOCK_FRAMES, PcmBlock, PcmQuelle};
use crate::schnitt::{
    Auftrag, Clip, HUELLE_MS, Kante, MAX_SEKUNDEN, Mass, Pegelbahn, SchnittFehler,
    clip_gain_sauber, huellwert, lage_in_samples, samples_je_takt, spur_klingt, spurbahn,
    spurstufe, wirksame_fades,
};

/// Ein Clip, wie ihn der Spieler liest: alles in Frames der Ausgabe, alle
/// Faktoren fertig multipliziert.
///
/// Was von der Quelle abhängt (ihre Abtastrate, ihre Länge), steht hier
/// noch nicht in Frames: `quelle_start_s` bleibt in Sekunden, bis der
/// dekodierte Track daneben liegt. Sonst müsste diese Rechnung dekodieren,
/// und dann wäre sie keine reine Rechnung mehr.
#[derive(Debug, Clone, PartialEq)]
pub struct Abspielclip {
    /// Der Pfad der Quelle, wie ihn das Modell nennt — der Schlüssel, unter
    /// dem der Spieler den dekodierten Track findet.
    pub pfad: std::path::PathBuf,
    /// Erster Ausgabe-Frame des Clips auf der Fläche.
    pub start: usize,
    /// Länge in Ausgabe-Frames, schon auf das Ende der Fläche gedeckelt.
    pub laenge: usize,
    /// Wo der Clip in seiner Quelle beginnt, in Sekunden.
    pub quelle_start_s: f64,
    /// Auf welcher Spur er liegt — der Index in `Auftrag::spuren`.
    ///
    /// Pegel und Panorama sind schon in `gain`/`gl`/`gr` hineingerechnet. Eine Kette
    /// ist kein Faktor, sondern ein Filter über die Summe einer Spur — und dafür
    /// muss der Renderer wissen, welche Clips zusammengehören.
    pub spur: usize,
    /// Clip-Pegel mal Spur-Pegel — einmal gerechnet, wie im Bounce.
    pub gain: f32,
    /// Panorama links und rechts (`pan_gains`).
    pub gl: f32,
    pub gr: f32,
    /// Die Einblendkante in Frames, mindestens die 5-ms-Hülle.
    pub ein: Kante,
    /// Die Ausblendkante in Frames, mindestens die 5-ms-Hülle.
    pub aus: Kante,
    /// Der Tempo-Angleich dieses Clips, unverändert aus dem Modell durchgereicht:
    /// `clip_bpm / projekt_bpm`, `1,0` heißt nichts tun.
    ///
    /// Er steht hier und nicht in der [`Quelle`], obwohl er die Quelle
    /// betrifft: Der Aufrufer muss ihn vor dem Dekodieren kennen — er
    /// gehört in den Schlüssel des Quellenspeichers, sonst bekäme ein
    /// zweiter Clip derselben Datei mit anderem Tempo den falschen Puffer.
    pub dehnung: f64,
    pub lokaler_warp: Option<std::sync::Arc<crate::schnitt_warp::WarpAbbildung>>,
}

/// Die ganze Fläche, spielfertig.
#[derive(Debug, Clone, PartialEq)]
pub struct Abspielliste {
    /// Länge der Fläche in Ausgabe-Frames — der letzte Clip endet hier.
    pub frames: usize,
    /// Ausgabe-Frames je Takt bei diesem Tempo und dieser Rate.
    pub je_takt: f64,
    /// Die Rate, in der diese Liste gerechnet ist — die des Geräts.
    pub abtastrate: u32,
    /// Nur die Clips, die auch klingen: stumme, solo-verdrängte und
    /// leere sind schon draussen.
    pub clips: Vec<Abspielclip>,
    /// Die Kette je Spur, Index für Index wie `Auftrag::spuren`.
    ///
    /// Vollständig und nicht gefiltert, obwohl die Clipliste gefiltert
    /// ist: `Abspielclip::spur` zeigt in diese Liste, und ein Loch darin
    /// verschöbe jeden Index dahinter. Was neutral ist, kostet in
    /// [`crate::schnitt_kette::Ketten`] ohnehin nichts.
    pub ketten: Vec<crate::schnitt_kette::Kette>,
    /// Die Pegelfahrt je Spur, Index für Index wie `Auftrag::spuren`: `None` für eine Spur ohne Fahrt und für
    /// eine eingefrorene (der Stem trägt sie schon) — dieselbe Entscheidung wie im Bounce (`schnitt::spurbahn`).
    /// Vollständig und nicht gefiltert, aus demselben Grund wie `ketten`.
    pub bahnen: Vec<Option<Pegelbahn>>,
}

impl Abspielliste {
    /// Der Takt zu einem Frame — für die Positionsanzeige.
    pub fn takt(&self, frame: usize) -> f64 {
        if self.je_takt > 0.0 {
            frame as f64 / self.je_takt
        } else {
            0.0
        }
    }

    /// Der Frame zu einem Takt — für Suchen und Bereiche. Vor dem Anfang
    /// wird geklemmt, hinter dem Ende auch: Ein Sprung hinter die Fläche
    /// wäre Stille, kein Fehler.
    pub fn frame(&self, takt: f64) -> usize {
        if !(takt.is_finite() && takt > 0.0) {
            return 0;
        }
        ((takt * self.je_takt).round() as usize).min(self.frames)
    }
}

/// Balancierter Intervallindex der hörbaren Clips.
///
/// Der Live-Renderer fragt je 2048er Fenster nur die Intervalle ab, die das Fenster
/// schneiden. Die Ausgabe bleibt anschließend nach Clipindex sortiert, damit sich
/// die verabredete Summierreihenfolge und damit der Klang nicht ändern.
#[derive(Debug, Clone)]
pub struct Aktivindex {
    knoten: Vec<Aktivknoten>,
    wurzel: Option<usize>,
}

#[derive(Debug, Clone, Copy)]
struct Aktivknoten {
    clip: usize,
    start: usize,
    ende: usize,
    max_ende: usize,
    links: Option<usize>,
    rechts: Option<usize>,
}

impl Aktivindex {
    pub fn neu(clips: &[Abspielclip]) -> Self {
        let mut reihe: Vec<usize> = (0..clips.len()).collect();
        reihe.sort_by_key(|&i| (clips[i].start, i));
        let mut knoten = Vec::with_capacity(clips.len());
        let wurzel = baue_aktivbaum(clips, &reihe, &mut knoten);
        Self { knoten, wurzel }
    }

    /// Schreibt die Clipindizes, die `[ab, ab + len)` schneiden, in `ziel`.
    pub fn aktive(&self, ab: usize, len: usize, ziel: &mut Vec<usize>) {
        ziel.clear();
        if len == 0 {
            return;
        }
        let bis = ab.saturating_add(len);
        suche_aktive(&self.knoten, self.wurzel, ab, bis, ziel);
        ziel.sort_unstable();
    }
}

fn baue_aktivbaum(
    clips: &[Abspielclip],
    reihe: &[usize],
    knoten: &mut Vec<Aktivknoten>,
) -> Option<usize> {
    if reihe.is_empty() {
        return None;
    }
    let mitte = reihe.len() / 2;
    let links = baue_aktivbaum(clips, &reihe[..mitte], knoten);
    let rechts = baue_aktivbaum(clips, &reihe[mitte + 1..], knoten);
    let clip = reihe[mitte];
    let start = clips[clip].start;
    let ende = start.saturating_add(clips[clip].laenge);
    let max_ende = links
        .into_iter()
        .chain(rechts)
        .map(|i| knoten[i].max_ende)
        .fold(ende, usize::max);
    let index = knoten.len();
    knoten.push(Aktivknoten {
        clip,
        start,
        ende,
        max_ende,
        links,
        rechts,
    });
    Some(index)
}

fn suche_aktive(
    knoten: &[Aktivknoten],
    index: Option<usize>,
    ab: usize,
    bis: usize,
    ziel: &mut Vec<usize>,
) {
    let Some(index) = index else { return };
    let k = knoten[index];
    if k.max_ende <= ab {
        return;
    }
    if let Some(links) = k.links
        && knoten[links].max_ende > ab
    {
        suche_aktive(knoten, Some(links), ab, bis, ziel);
    }
    if k.start < bis && k.ende > ab {
        ziel.push(k.clip);
    }
    if k.start < bis {
        suche_aktive(knoten, k.rechts, ab, bis, ziel);
    }
}

/// Rechnet die Abspielliste aus einem Auftrag.
///
/// Dieselben Prüfungen wie `schnitt::rendere`, in derselben Reihenfolge — bis auf die
/// letzte: leer → Tempo → zu lang. Ein Auftrag, in dem nichts klingt, ist für den Bounce
/// ein Fehler und für den Spieler Stille.
pub fn baue(auftrag: &Auftrag) -> Result<Abspielliste, SchnittFehler> {
    if auftrag.clips.is_empty() {
        return Err(SchnittFehler::Leer);
    }
    let je_takt = samples_je_takt(auftrag.tempo, auftrag.abtastrate)
        .ok_or(SchnittFehler::Tempo(auftrag.tempo))?;
    let mut ende_frames: f64 = 0.0;
    for c in &auftrag.clips {
        let bis = (c.start_takt + c.laenge_takte) * je_takt;
        if bis > ende_frames {
            ende_frames = bis;
        }
    }
    let sekunden = ende_frames / f64::from(auftrag.abtastrate);
    if !sekunden.is_finite() || sekunden > MAX_SEKUNDEN {
        return Err(SchnittFehler::ZuLang { sekunden });
    }
    let frames = crate::schnitt::schlussframe(ende_frames);
    let huelle = ((HUELLE_MS / 1000.0) * f64::from(auftrag.abtastrate)).round() as usize;
    let irgendwo_solo = auftrag.spuren.iter().any(|s| s.solo);

    // Dieselbe Hoerbarkeitsregel wie `rendere()`, und die Kanten ueber alle
    // Clips auf einmal: Eine Ueberlappung setzt die Blende beider Nachbarn,
    // das kann kein Clip fuer sich allein wissen.
    let hoerbare: Vec<bool> = auftrag
        .clips
        .iter()
        .map(|c| klingt(c, auftrag, irgendwo_solo))
        .collect();
    let mass = Mass {
        je_takt,
        ziel_rate: auftrag.abtastrate,
        huelle,
        // Der Spieler kennt keinen Bereich. Er liest die ganze Fläche und springt
        // darin; der Versatz gehört dem Export, und `wirksame_fades` liest ihn ohnehin
        // nicht.
        versatz: 0,
    };
    // Dieselbe Zeile wie im Bounce: Der Stem einer eingefrorenen Spur bekommt keine zweite Randhülle.
    let kanten = wirksame_fades(&auftrag.clips, &auftrag.spuren, mass, frames, &hoerbare);

    let mut clips = Vec::with_capacity(auftrag.clips.len());
    for (i, c) in auftrag.clips.iter().enumerate() {
        if !hoerbare[i] {
            continue;
        }
        let Some(clip) = uebersetze(c, auftrag, je_takt, frames, kanten[i]) else {
            continue;
        };
        clips.push(clip);
    }
    // Und wenn nichts davon klingt, ist das hier kein Fehler.
    //
    // Der Bounce weist „alles stumm" ab, und zu Recht: Eine WAV ohne einen einzigen
    // Abtastwert über null ist keine Datei, die jemand haben will.
    Ok(Abspielliste {
        frames,
        je_takt,
        abtastrate: auftrag.abtastrate,
        clips,
        // Geheilt beim Bauen, nicht beim Rechnen. Was aus dem Protokoll kommt, wird
        // einmal hier zurechtgerückt; der Renderer bekommt nur noch gültige Zahlen und
        // muss je Fenster keine prüfen.
        ketten: auftrag
            .spuren
            .iter()
            .map(|s| {
                if s.eingefroren {
                    crate::schnitt_kette::Kette::default()
                } else {
                    s.kette.geheilt()
                }
            })
            .collect(),
        // Die Pegelfahrt je Spur aus derselben Entscheidung wie im Bounce: keine auf einer eingefrorenen
        // Spur, und eine Spur ohne Fahrt bleibt `None` (der Mischcode multipliziert dann nicht).
        bahnen: auftrag
            .spuren
            .iter()
            .map(|s| spurbahn(s).copied())
            .collect(),
    })
}

/// Ein Clip des Modells wird ein Clip des Spielers — oder `None`, wenn er nicht klingt oder nichts
/// von ihm auf der Fläche liegt. Dieselbe Regel wie `rendere()` (`schnitt::spur_klingt`): Die Spur
/// ist hoerbar (Stumm/Solo) und ihr Pegel ist nicht minus unendlich. Eine Spur, die es nicht gibt,
/// klingt neutral.
fn klingt(c: &Clip, auftrag: &Auftrag, irgendwo_solo: bool) -> bool {
    if c.gain == 0.0 {
        return false;
    }
    match auftrag.spuren.get(c.spur) {
        None => true,
        Some(s) => spur_klingt(s, irgendwo_solo),
    }
}

fn uebersetze(
    c: &Clip,
    auftrag: &Auftrag,
    je_takt: f64,
    frames: usize,
    kanten: (Kante, Kante),
) -> Option<Abspielclip> {
    // Spurpegel und Panorama: eine Spur, die es nicht gibt, ist neutral — genau wie im Bounce
    // (`Stufe::NEUTRAL`). Eine eingefrorene Spur auch: Ihr Stem trägt die Stufe schon, und
    // `spurstufe` ist die eine Stelle für Bounce und Abspielkopf.
    let (g_spur, gl, gr) = match auftrag.spuren.get(c.spur) {
        None => (1.0, 1.0, 1.0),
        Some(s) => spurstufe(s),
    };
    // Die Lage kommt aus der einen Funktion des Bounce: das Ende ist `round(start + länge)`, die Länge `ende −
    // start`. Start und Länge hier einzeln zu runden legte das Ende bei krummen Takten in rund 25 % der Fälle um
    // einen Frame anders als die Datei — und `wirksame_fades`, das die Lage des Bounce nimmt, hätte seine Hüllkanten
    // auf eine Länge gesetzt, die der Clip des Spielers nicht hat.
    let (start, laenge) = lage_in_samples(c, je_takt, frames);
    if laenge == 0 {
        return None;
    }
    let (ein, aus) = kanten;
    Some(Abspielclip {
        pfad: c.pfad.clone(),
        start,
        laenge,
        quelle_start_s: c.quelle_start_s,
        spur: c.spur,
        // Der Clippegel wird hier auf seine Decke gebracht — dieselbe Klemme, die
        // `mische_clip` im Bounce setzt, an der Stelle, an der der Abspielkopf den Pegel fertig
        // rechnet. Für jeden Pegel unter der Decke ändert sich kein Bit.
        gain: clip_gain_sauber(c.gain) * g_spur,
        gl,
        gr,
        ein,
        aus,
        dehnung: crate::schnitt_warp::dehnung_sauber(c.dehnung),
        lokaler_warp: c.lokaler_warp.clone(),
    })
}

/// Geteilter Besitz einer Quelle des Live-Schnitts.
///
/// Normale Quellen tragen nur Dateifassung und Decoderparameter. Nur der bestehende
/// WSOLA-Weg bleibt als begrenzter Vollpuffer erhalten, weil seine blockweise
/// Fortsetzung einen zusätzlichen zustandsbehafteten Stretch-Streamer benötigt.
#[derive(Debug, Clone)]
pub enum Quellbasis {
    Blockweise(PcmQuelle),
    Warp(RessourcenLeihe<TrackPuffer>),
    /// Ein Lease hält den gesamten vorberechneten, gemeinsamen Gruppen-/Instrumentpack.
    Arrangement {
        pack: RessourcenLeihe<crate::schnitt::arrangement::ArrangementPack>,
        spur: usize,
    },
    /// Ein vollständig dekodierter Track im Speicher.
    ///
    /// Nur für die Tests dieser Datei und die des Renderers: Sie halten die
    /// Mischrechnung Bit für Bit gegen den Bounce (`fenster_klingt_wie_der_bounce`),
    /// und dafür braucht es eine Quelle ohne Vorhalte, Blöcke und Broker.
    #[cfg(test)]
    Voll(GeteilterTrack),
}

impl Quellbasis {
    pub fn residente_bytes(&self) -> u64 {
        match self {
            // Feste Planhülle je aktive Quelle. Der globale Cache kann die
            // Blöcke zwischen Quellen, Decks und Plänen teilen.
            Self::Blockweise(_) => {
                crate::ressourcen::pcm_stream::VORHALTE_SLOTS as u64
                    * crate::ressourcen::pcm_stream::PCM_BLOCK_BYTES_MAX
            }
            Self::Warp(puffer) => puffer.bytes(),
            Self::Arrangement { pack, spur } => {
                if *spur == 0 {
                    pack.bytes()
                } else {
                    0
                }
            }
            #[cfg(test)]
            Self::Voll(puffer) => puffer
                .frames()
                .saturating_mul(usize::from(puffer.kanaele()))
                .saturating_mul(std::mem::size_of::<f32>())
                as u64,
        }
    }

    pub fn abtastrate(&self) -> u32 {
        match self {
            Self::Blockweise(quelle) => quelle.info().abtastrate,
            Self::Warp(puffer) => puffer.abtastrate(),
            Self::Arrangement { pack, .. } => pack.rate,
            #[cfg(test)]
            Self::Voll(puffer) => puffer.abtastrate(),
        }
    }

    pub fn frames(&self) -> Option<u64> {
        match self {
            Self::Blockweise(quelle) => quelle.info().frames,
            Self::Warp(puffer) => Some(puffer.frames() as u64),
            Self::Arrangement { pack, .. } => Some(pack.frames as u64),
            #[cfg(test)]
            Self::Voll(puffer) => Some(puffer.frames() as u64),
        }
    }

    pub fn pcm_quelle(&self) -> Option<&PcmQuelle> {
        match self {
            Self::Blockweise(quelle) => Some(quelle),
            Self::Warp(_) | Self::Arrangement { .. } => None,
            #[cfg(test)]
            Self::Voll(_) => None,
        }
    }
}

/// Eine Quelle, an einen Clip gebunden.
#[derive(Debug, Clone)]
pub struct Quelle {
    pub basis: Quellbasis,
    /// Quell-Frames je Ausgabe-Frame.
    pub schritt: f64,
    /// Erster Quell-Frame des Clips, in Quell-Frames (nicht gerundet).
    pub quelle_start: f64,
}

impl Quelle {
    /// Bindet einen dekodierten Track an einen Clip der Liste.
    ///
    /// `puffer` ist die Quelle, die der Clip wirklich liest — also die gedehnte,
    /// wenn er einen Tempo-Angleich hat.
    ///
    /// Warum `#[cfg(test)]`: siehe [`Quellbasis::Voll`].
    #[cfg(test)]
    pub fn binde(clip: &Abspielclip, puffer: GeteilterTrack, ziel_rate: u32) -> Self {
        Self::binde_basis(clip, Quellbasis::Voll(puffer), ziel_rate)
    }

    pub fn binde_basis(clip: &Abspielclip, basis: Quellbasis, ziel_rate: u32) -> Self {
        let rate = f64::from(basis.abtastrate());
        // Unverändert auch beim Tempo-Angleich: WSOLA dehnt die Zeit
        // und lässt die Abtastrate stehen.
        let schritt = rate / f64::from(ziel_rate);
        // Ungleiche Raten rechnen den Kern der Offlinestufe: Seine Tabelle (rund 100 ms)
        // entsteht hier, wo gebunden wird, und nicht im ersten Fenster des Renderers. Gleiche Rate
        // reicht durch und braucht ihn nie.
        if schritt != 1.0 {
            let _ = kern_fuer(Stufe::Offline);
        }
        Self {
            schritt,
            // Eine von genau zwei Stellen, an denen der Quellstart
            // mitgedehnt wird (die andere ist `mische_clip` im Bounce).
            quelle_start: crate::schnitt_warp::quellstart(
                clip.quelle_start_s,
                clip.dehnung,
                clip.lokaler_warp.as_deref(),
            ) * rate,
            basis,
        }
    }

    pub fn ist_blockweise(&self) -> bool {
        matches!(&self.basis, Quellbasis::Blockweise(_))
    }

    pub fn pcm_quelle(&self) -> Option<&PcmQuelle> {
        self.basis.pcm_quelle()
    }

    /// Bestimmt die festen PCM-Blöcke, die dieses Ausgabefenster liest. Das ganze Fenster des
    /// Lesekopfs gehört dazu: um jede Quellstelle [`reichweite_fest`] Frames nach beiden Seiten
    /// — bei gleicher Rate nur der eine Nachbarframe, sonst 80 Frames (Aufwärtswandlung) bis
    /// `⌈80 / skala⌉` (Abwärts, bis 640).
    pub fn benoetigte_bloecke(
        &self,
        clip: &Abspielclip,
        ab: usize,
        len: usize,
        ziel: &mut Vec<u64>,
    ) {
        ziel.clear();
        if !self.ist_blockweise() || len == 0 {
            return;
        }
        let von = ab.max(clip.start);
        let ende = ab
            .saturating_add(len)
            .min(clip.start.saturating_add(clip.laenge));
        if von >= ende {
            return;
        }
        let erste = self.quelle_start + (von - clip.start) as f64 * self.schritt;
        let letzte = self.quelle_start + (ende - 1 - clip.start) as f64 * self.schritt;
        if letzte < 0.0 || !erste.is_finite() || !letzte.is_finite() {
            return;
        }
        // Das Fenster um die Stelle `ganz` ist `[ganz − r + 1, ganz + r]`; bei `r = 1` genau die
        // beiden Frames einer linearen Interpolation.
        let reichweite = reichweite_fest(self.schritt) as u64;
        let erster_frame = (erste.max(0.0).floor() as u64).saturating_sub(reichweite - 1);
        let letzter_frame = (letzte.max(0.0).floor() as u64).saturating_add(reichweite);
        let frames = self.basis.frames().unwrap_or(u64::MAX);
        // Auch der letzte Frame will seinen Block.
        if crate::schnitt::hinter_der_quelle(erster_frame, frames) {
            return;
        }
        let letzter_frame = letzter_frame.min(frames.saturating_sub(1));
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut von_block = erster_frame / block * block;
        let bis_block = letzter_frame / block * block;
        loop {
            ziel.push(von_block);
            if von_block >= bis_block {
                break;
            }
            von_block = von_block.saturating_add(block);
        }
    }

    #[inline]
    fn frame(&self, frame: usize, vorhalt: &[RessourcenLeihe<PcmBlock>]) -> Option<(f32, f32)> {
        match &self.basis {
            #[cfg(test)]
            Quellbasis::Voll(puffer) => Some(puffer.frame(frame)),
            Quellbasis::Warp(puffer) => Some(puffer.frame(frame)),
            Quellbasis::Arrangement { pack, spur } => {
                pack.stems.get(*spur).map(|s| s.pcm.frame(frame))
            }
            Quellbasis::Blockweise(_) => vorhalt.iter().find_map(|b| b.frame(frame as u64)),
        }
    }

    /// Das Frame `i` für den Lesekopf: Der Kern reicht bis zu `H` Frames über die Ränder der
    /// Quelle hinaus, und dort ist Stille — nicht ein Fehlen. `None` bleibt für eine Lücke im
    /// Vorhalt (ein Block, der noch nicht da ist).
    #[inline]
    pub(crate) fn fenster_frame(
        &self,
        i: i64,
        quelle_frames: u64,
        vorhalt: &[RessourcenLeihe<PcmBlock>],
    ) -> Option<(f32, f32)> {
        if i < 0 || i as u64 >= quelle_frames {
            return Some((0.0, 0.0));
        }
        self.frame(i as usize, vorhalt)
    }
}

/// Rendert ein Fenster der Fläche: die Ausgabe-Frames `ab .. ab + len`,
/// mit `len = ziel.len() / 2`, als verschränktes Stereo in `ziel`.
///
/// Dieselbe Rechnung wie `schnitt::mische_clip`, in derselben Reihenfolge. Der
/// Test `fenster_klingt_wie_der_bounce` hält beide Bit für Bit aneinander; wer eines
/// ändert, ändert beide.
#[cfg(test)]
pub fn rendere_fenster(
    liste: &Abspielliste,
    quellen: &[Quelle],
    ab: usize,
    ziel: &mut [f32],
    ketten: &mut crate::schnitt_kette::Ketten,
) {
    rendere_fenster_auswahl(liste, quellen, None, &[], ab, ziel, ketten);
}

/// Streamingfassung für den Renderer. `aktive` stammt aus [`Aktivindex`],
/// `vorhalte[i]` enthält ausschließlich fertig dekodierte Blöcke für
/// `quellen[i]`. Die Funktion selbst führt weder I/O noch Decoderarbeit aus.
pub fn rendere_fenster_vorgehalten(
    liste: &Abspielliste,
    quellen: &[Quelle],
    aktive: &[usize],
    vorhalte: &[Vec<RessourcenLeihe<PcmBlock>>],
    ab: usize,
    ziel: &mut [f32],
    ketten: &mut crate::schnitt_kette::Ketten,
) {
    rendere_fenster_auswahl(liste, quellen, Some(aktive), vorhalte, ab, ziel, ketten);
}

fn rendere_fenster_auswahl(
    liste: &Abspielliste,
    quellen: &[Quelle],
    aktive: Option<&[usize]>,
    vorhalte: &[Vec<RessourcenLeihe<PcmBlock>>],
    ab: usize,
    ziel: &mut [f32],
    ketten: &mut crate::schnitt_kette::Ketten,
) {
    ziel.fill(0.0);
    let len = ziel.len() / 2;
    if len == 0 {
        return;
    }
    // Durchgang 1: alles ohne Kette, direkt in die Summe.
    fuer_jeden_aktiven(aktive, liste.clips.len().min(quellen.len()), |i| {
        let c = &liste.clips[i];
        let q = &quellen[i];
        if ketten.hat(c.spur) {
            return;
        }
        mische_fenster(
            c,
            q,
            vorhalte.get(i).map(Vec::as_slice).unwrap_or(&[]),
            ab,
            ziel,
            liste.bahnen.get(c.spur).and_then(Option::as_ref),
            liste.je_takt,
        );
    });
    if ketten.leer() {
        return;
    }
    // Durchgang 2: je Kettenspur erst mischen, dann filtern.
    let (zuege, kratz) = ketten.teile(len);
    for (spur, zug) in zuege.iter_mut() {
        kratz.fill(0.0);
        // Führt die Hand die Pegelfahrt, schweigt die Fahrt des Plans; den Wert der Hand trägt der Zug als Faktor.
        let ohne_bahn = zug.ohne_bahn();
        fuer_jeden_aktiven(aktive, liste.clips.len().min(quellen.len()), |i| {
            let c = &liste.clips[i];
            let q = &quellen[i];
            if c.spur != *spur {
                return;
            }
            mische_fenster(
                c,
                q,
                vorhalte.get(i).map(Vec::as_slice).unwrap_or(&[]),
                ab,
                kratz,
                if ohne_bahn {
                    None
                } else {
                    liste.bahnen.get(c.spur).and_then(Option::as_ref)
                },
                liste.je_takt,
            );
        });
        for n in 0..len {
            let (l, r) = zug.schritt(kratz[n * 2], kratz[n * 2 + 1]);
            ziel[n * 2] += l;
            ziel[n * 2 + 1] += r;
        }
    }
}

#[inline]
fn fuer_jeden_aktiven(aktive: Option<&[usize]>, anzahl: usize, mut anwenden: impl FnMut(usize)) {
    if let Some(aktive) = aktive {
        for &i in aktive {
            if i < anzahl {
                anwenden(i);
            }
        }
    } else {
        for i in 0..anzahl {
            anwenden(i);
        }
    }
}

/// Ein Clip in ein Fenster — die Rechnung, die `schnitt::mische_clip`
/// offline macht.
///
/// Eine eigene Funktion, weil `rendere_fenster` zwei Durchgänge hat: Clips ohne Kette gehen in die Summe,
/// Clips mit Kette in den Kratzpuffer ihrer Spur. Zwei Kopien dieser Schleife wären zwei Stellen, an denen die
/// Interpolation auseinanderlaufen kann.
#[inline]
fn mische_fenster(
    c: &Abspielclip,
    q: &Quelle,
    vorhalt: &[RessourcenLeihe<PcmBlock>],
    ab: usize,
    ziel: &mut [f32],
    bahn: Option<&Pegelbahn>,
    je_takt: f64,
) {
    let frames = q.basis.frames().unwrap_or(u64::MAX);
    mische_fenster_mit_leser(c, q, ab, ziel, bahn, je_takt, |f| {
        q.fenster_frame(f, frames, vorhalt)
    });
}

pub(crate) fn mische_fenster_mit_leser(
    c: &Abspielclip,
    q: &Quelle,
    ab: usize,
    ziel: &mut [f32],
    bahn: Option<&Pegelbahn>,
    je_takt: f64,
    mut lies: impl FnMut(i64) -> Option<(f32, f32)>,
) {
    let len = ziel.len() / 2;
    let bis = ab.saturating_add(len);
    let clip_bis = c.start.saturating_add(c.laenge);
    let von = ab.max(c.start);
    let ende = bis.min(clip_bis);
    if von >= ende {
        return;
    }
    let quelle_frames = q.basis.frames().unwrap_or(u64::MAX);
    // Der Wert an einer Stelle ist der des Wandlerkerns: gleiche Rate reicht durch (bitgleich),
    // sonst ein bandbegrenzt interpolierter Wert — dieselbe Rechnung wie `schnitt::mische_clip`, aus
    // demselben Lesekopf (`mit_render_lesekopf`, Offlinestufe); der Kern entsteht dort vor der
    // Schleife, bei ungleicher Rate (`q.schritt`).
    mit_render_lesekopf(q.schritt, |kopf| {
        for n in von..ende {
            let k = n - c.start;
            let pos = q.quelle_start + (k as f64) * q.schritt;
            if pos < 0.0 {
                continue;
            }
            let i = pos.floor() as usize;
            // Dieselbe Bedingung wie im Bounce: Der letzte gültige Quellframe wird gelesen. Sie ist
            // eine Funktion für beide, ohne `i + 1` — `i` kommt aus einem gesättigten `as usize`, und
            // `usize::MAX + 1` wäre im Debug-Build ein Panic im Renderer-Thread (kein Callback-Absturz,
            // aber Dauerstille).
            if crate::schnitt::hinter_der_quelle(i as u64, quelle_frames) {
                break;
            }
            let Some((l, r)) = kopf.lies_fest(pos, q.schritt, &mut lies) else {
                continue;
            };
            let mut g = c.gain * huellwert(k, c.laenge, c.ein, c.aus);
            // Die Pegelfahrt der Spur: aus der absoluten Stelle der Fläche (`n`), wie im Bounce (`start + n`) —
            // ein Fenster, das irgendwo beginnt, rechnet denselben Wert wie ein Lauf von Frame 0.
            if let Some(b) = bahn {
                g *= b.faktor_bei(n, je_takt);
            }
            let z = (n - ab) * 2;
            ziel[z] += l * g * c.gl;
            ziel[z + 1] += r * g * c.gr;
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schnitt::{Spur, db_zu_linear_bounce, pan_gains};
    use std::path::PathBuf;

    /// Schreibt eine kurze Stereo-WAV mit einer ansteigenden Rampe — damit
    /// jeder Frame einen anderen Wert trägt und ein Versatz um ein Frame
    /// auffiele. Wert unter 0,25, damit der Bounce nie klemmt.
    fn rampe(ordner: &std::path::Path, name: &str, frames: usize, rate: u32) -> PathBuf {
        let pfad = ordner.join(name);
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let v = 0.2 * (n as f32 / frames as f32);
            pcm.push(v);
            pcm.push(-v * 0.5);
        }
        let mut w = crate::aufnahme::WavSchreiber::neu(&pfad, rate, 2).unwrap();
        w.schreibe(&pcm).unwrap();
        w.sichere().unwrap();
        pfad
    }

    /// Die Ketten einer Liste, so wie der Renderer sie haelt.
    fn baue_ketten(liste: &Abspielliste) -> crate::schnitt_kette::Ketten {
        crate::schnitt_kette::Ketten::neu(&liste.ketten, liste.abtastrate, 0)
    }

    fn tempordner(name: &str) -> crate::testordner::Testordner {
        crate::testordner::Testordner::neu(&format!("spieler-{name}"))
    }

    /// Das Fenster rechnet dasselbe wie der Bounce — Bit für Bit, in Blöcken
    /// zusammengesetzt. Zwei Clips auf zwei Spuren mit Pegel und Panorama,
    /// der zweite mit einer anderen Abtastrate (Interpolation) und mit
    /// gesetzter Blende.
    #[test]
    fn fenster_klingt_wie_der_bounce() {
        let ordner = tempordner("bounce");
        let a = rampe(&ordner, "a.wav", 48_000, 48_000);
        let b = rampe(&ordner, "b.wav", 44_100, 44_100);
        let mut clip_b = Clip {
            pfad: b,
            start_takt: 0.5,
            laenge_takte: 1.0,
            quelle_start_s: 0.1,
            gain: 0.8,
            spur: 1,
            einblend_takte: 0.1,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        clip_b.ausblend_takte = 0.25;
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![
                Clip {
                    pfad: a,
                    start_takt: 0.0,
                    laenge_takte: 0.5,
                    quelle_start_s: 0.0,
                    gain: 1.0,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                clip_b,
            ],
            spuren: vec![
                Spur {
                    db: -3.0,
                    pan: 0.4,
                    ..Spur::default()
                },
                Spur {
                    pan: -0.7,
                    ..Spur::default()
                },
            ],
            master_db: 0.0,
        };
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        assert!(
            bounce.spitze <= 1.0,
            "sonst klemmt der Bounce, und der Vergleich hinkt"
        );

        let liste = baue(&auftrag).unwrap();
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        assert_eq!(liste.frames, bounce.frames, "beide sehen dasselbe Ende");

        // In krummen Blöcken zusammensetzen - die Grenzen fallen nirgends mit Clipkanten
        // zusammen. In mehreren Blockgrößen: Der zweite Clip hat 44,1 kHz gegen 48
        // kHz, also rechnet der Lesekopf den Wandlerkern mit einem Ring, der von Fenster
        // zu Fenster neu beginnt; sein Ergebnis darf nie davon abhängen, wo ein Fenster
        // endet.
        for block in [128usize, 480, 1_000, 1_024] {
            let mut zusammen = vec![0.0f32; liste.frames * 2];
            let mut fenster = vec![0.0f32; block * 2];
            let mut ketten = baue_ketten(&liste);
            let mut ab = 0;
            while ab < liste.frames {
                let len = block.min(liste.frames - ab);
                rendere_fenster(&liste, &quellen, ab, &mut fenster[..len * 2], &mut ketten);
                zusammen[ab * 2..(ab + len) * 2].copy_from_slice(&fenster[..len * 2]);
                ab += len;
            }
            let abweichend = zusammen
                .iter()
                .zip(&bounce.pcm)
                .position(|(x, y)| x.to_bits() != y.to_bits());
            assert_eq!(
                abweichend,
                None,
                "Block {block}: erste Abweichung bei Sample {abweichend:?} von {}",
                zusammen.len()
            );
        }
        // Kontrolle: Es klingt ueberhaupt etwas - ein Vergleich zweier
        // Nullpuffer bestuende auch.
        assert!(bounce.spitze > 0.05, "Spitze {}", bounce.spitze);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Auch gedehnt rechnen Spieler und Bounce dasselbe.
    ///
    /// Der Tempo-Angleich sitzt in beiden Pfaden vor dem Mischen, und beide
    /// dehnen den Quellstart mit derselben Funktion. Dieser Test hält sie
    /// Bit für Bit aneinander — wie sein ungedehnter Zwilling darüber.
    #[test]
    fn fenster_klingt_wie_der_bounce_auch_gedehnt() {
        let ordner = tempordner("warp");
        let a = rampe(&ordner, "a.wav", 96_000, 48_000);
        let dehnung = 128.0 / 124.0;
        let auftrag = Auftrag {
            tempo: 124.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad: a,
                start_takt: 0.0,
                laenge_takte: 0.5,
                // Nicht null, damit der gedehnte Quellstart wirklich
                // geprüft wird: Bei 0 wäre jede Dehnung folgenlos.
                quelle_start_s: 0.3,
                gain: 0.8,
                spur: 0,
                einblend_takte: 0.05,
                ausblend_takte: 0.05,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung,

                lokaler_warp: None,
            }],
            spuren: vec![Spur {
                db: -3.0,
                pan: 0.2,
                ..Spur::default()
            }],
            master_db: 0.0,
        };
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        let liste = baue(&auftrag).unwrap();
        assert_eq!(
            liste.clips[0].dehnung, dehnung,
            "die Dehnung erreicht die Liste"
        );

        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let roh = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                let puffer = crate::schnitt_warp::quelle_fuer(roh, c.dehnung);
                Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();

        const BLOCK: usize = 1_000;
        let mut zusammen = vec![0.0f32; liste.frames * 2];
        let mut fenster = vec![0.0f32; BLOCK * 2];
        let mut ketten = baue_ketten(&liste);
        let mut ab = 0;
        while ab < liste.frames {
            let len = BLOCK.min(liste.frames - ab);
            rendere_fenster(&liste, &quellen, ab, &mut fenster[..len * 2], &mut ketten);
            zusammen[ab * 2..(ab + len) * 2].copy_from_slice(&fenster[..len * 2]);
            ab += len;
        }
        let abweichend = zusammen
            .iter()
            .zip(&bounce.pcm)
            .position(|(x, y)| x.to_bits() != y.to_bits());
        assert_eq!(
            abweichend, None,
            "erste Abweichung bei Sample {abweichend:?}"
        );
        // Kontrolle: Es klingt ueberhaupt etwas, und es klingt anders als
        // ohne Dehnung - sonst bestünde der Vergleich auch bei totem Warp.
        //
        // 0,02 und nicht 0,05, und die Zahl ist gerechnet: Die Rampe steigt auf 0,2
        // über zwei Sekunden; der halbe Takt ab Quellsekunde 0,31 liest 0,031..0,128 und
        // wird mit 0,8 (Clip) mal 0,708 (-3 dB) gedaempft.
        assert!(bounce.spitze > 0.02, "Spitze {}", bounce.spitze);
        let mut ohne = auftrag;
        ohne.clips[0].dehnung = 1.0;
        let flach = crate::schnitt::rendere(&ohne).unwrap();
        assert!(
            flach
                .pcm
                .iter()
                .zip(&bounce.pcm)
                .any(|(x, y)| (x - y).abs() > 1e-6),
            "mit und ohne Dehnung darf nicht dasselbe herauskommen"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Der Bounce rechnet die Lage über eine Funktion, `schnitt::lage_in_samples`: das Ende ist `round(start +
    /// länge)`, die Länge `ende − start`. `uebersetze` nimmt dieselbe Funktion: Einzeln gerundet (`round(start) +
    /// round(länge)`) hörte die Vorschau ein Ende, das die Datei nicht hat.
    #[test]
    fn der_abspielkopf_legt_krumme_clips_auf_dieselben_frames_wie_der_bounce() {
        let tempo = 133.5;
        let rate = 44_100u32;
        let je_takt = samples_je_takt(tempo, rate).expect("Tempo");
        let clip_bei = |start: f64, laenge: f64, pfad: &std::path::Path| Clip {
            pfad: pfad.to_path_buf(),
            start_takt: start,
            laenge_takte: laenge,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        let auftrag_mit = |clip: Clip| Auftrag {
            tempo,
            abtastrate: rate,
            clips: vec![clip],
            spuren: vec![Spur::default()],
            master_db: 0.0,
        };
        // Das Raster: Start und Länge laufen mit teilerfremden Schritten, kein Wert liegt auf einem Frame.
        let raster =
            || (1..=400).map(|k| (f64::from(k) * 0.0173, 0.05 + f64::from(k % 13) * 0.0381));
        let weicht_ab = |s: f64, l: f64| {
            let alt = (s * je_takt).round() + (l * je_takt).round();
            let neu = ((s + l) * je_takt).round();
            // Genau auf einem halben Frame entscheidet das letzte Bit; solche Fälle zählen nicht.
            let halb = (((s + l) * je_takt).fract() - 0.5).abs() < 1e-6;
            !halb && alt != neu
        };
        let abweichend = raster().filter(|&(s, l)| weicht_ab(s, l)).count();
        assert!(
            abweichend >= 50,
            "Kontrolle des Rasters: Es muss Fälle geben, in denen einzeln gerundete Start- und Längenwerte abweichen ({abweichend} von 400)"
        );
        // An der Liste: Start und Länge sind die der einen Funktion.
        let pfad = std::path::PathBuf::from("irgendwo.wav");
        let mut falsch = 0;
        let mut erstes = None;
        for (s, l) in raster() {
            let clip = clip_bei(s, l, &pfad);
            let liste = baue(&auftrag_mit(clip.clone())).expect("Liste");
            let soll = crate::schnitt::lage_in_samples(&clip, je_takt, liste.frames);
            let ist = (liste.clips[0].start, liste.clips[0].laenge);
            if ist != soll {
                falsch += 1;
                erstes.get_or_insert((s, l, ist, soll));
            }
        }
        assert_eq!(
            falsch, 0,
            "{falsch} von 400 Clips liegen im Abspielkopf anders als im Bounce; der erste (Start, Länge, ist, soll): {erstes:?}"
        );

        // Am Klang: ein Clip aus dem Raster, bei dem gemeinsam und einzeln gerundetes Ende abweichen, mit
        // Ein- und Ausblende.
        let (s, l) = raster()
            .find(|&(s, l)| weicht_ab(s, l))
            .expect("das Raster hat abweichende Fälle");
        let ordner = tempordner("krumm");
        let quelle = rampe(&ordner, "k.wav", 44_100 * 8, rate);
        let mut clip = clip_bei(s, l, &quelle);
        // Ab Sekunde 4 steht die Rampe bei 0,1: Am Anfang der Quelle wäre jeder Wert so klein, dass ein Versatz um
        // einen Frame unter der Messschwelle läge.
        clip.quelle_start_s = 4.0;
        clip.einblend_takte = 0.01;
        clip.ausblend_takte = 0.02;
        let auftrag = auftrag_mit(clip);
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        let liste = baue(&auftrag).unwrap();
        assert_eq!(liste.frames, bounce.frames, "beide sehen dasselbe Ende");
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        let mut zusammen = vec![0.0f32; liste.frames * 2];
        let mut fenster = vec![0.0f32; 1_000 * 2];
        let mut ketten = baue_ketten(&liste);
        let mut ab = 0;
        while ab < liste.frames {
            let len = 1_000.min(liste.frames - ab);
            rendere_fenster(&liste, &quellen, ab, &mut fenster[..len * 2], &mut ketten);
            zusammen[ab * 2..(ab + len) * 2].copy_from_slice(&fenster[..len * 2]);
            ab += len;
        }
        let abweichend_ab = zusammen
            .iter()
            .zip(&bounce.pcm)
            .position(|(x, y)| x.to_bits() != y.to_bits());
        assert_eq!(
            abweichend_ab, None,
            "Clip bei Start {s} Länge {l} Takte: Abspielkopf und Bounce weichen ab Sample {abweichend_ab:?} voneinander ab"
        );
        // Kontrolle: Es klingt etwas, und das Ende des Clips liegt im Fenster (kein Vergleich zweier Nullpuffer).
        assert!(bounce.spitze > 0.01, "Spitze {}", bounce.spitze);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Eine Kette neutraler Nähte klingt im Spieler wie im Bounce — und wie der ganze Clip:
    /// Vorschau und Datei lesen dieselbe Clipliste (`ws::schnitt_clips_vom_draht` legt die Ketten
    /// einmal, für beide), also rechnen sie dieselben Hüllen — es gibt keine zweite Fadeberechnung.
    /// Gezeigt bei einem krummen Tempo (133,5 bpm, die Schnitte liegen nicht auf ganzen Frames) und
    /// einer Quelle mit anderer Rate (44,1 gegen 48 kHz, der Wandlerkern): Die Fenster in vier
    /// Blockgrößen sind Bit für Bit der Bounce, und der Bounce ist bis auf ≤ 1e-6 der ganze Clip.
    /// Kontrolle: Ohne Beschreibung sind es drei Clips, und der Bounce weicht vom ganzen Clip ab.
    #[test]
    fn eine_kette_neutraler_naehte_klingt_im_spieler_wie_im_bounce_und_wie_der_ganze_clip() {
        use crate::schnitt::{Beschreibung, Stueck, TonhoeheModus, lege_ketten_zusammen};

        let ordner = tempordner("kette");
        let datei = rampe(&ordner, "k.wav", 96_000, 44_100);
        let tempo = 133.5f64;
        let sek_je_takt = 4.0 * 60.0 / tempo;
        let rund6 = |x: f64| (x * 1e6).round() / 1e6;
        let (start, ende, quelle0) = (0.25f64, 0.85f64, 0.1f64);
        let teil = |von: f64, bis: f64| Clip {
            pfad: datei.clone(),
            start_takt: von,
            laenge_takte: rund6(bis - von),
            quelle_start_s: rund6(quelle0 + (von - start) * sek_je_takt),
            gain: 0.8,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        };
        let stueck = |clip: Clip| Stueck {
            beschreibung: Some(Beschreibung {
                quelle_start_s: clip.quelle_start_s,
                gain: clip.gain,
                dehnung: clip.dehnung,
                polaritaet: false,
                versatz_ms: 0.0,
                tonhoehe_halbtoene: 0.0,
                tonhoehe_modus: TonhoeheModus::Geschwindigkeit,
            }),
            clip,
        };
        let schnitte = [start, 0.412_345, 0.678_901, ende];
        let teile: Vec<Clip> = schnitte.windows(2).map(|w| teil(w[0], w[1])).collect();
        let spuren = vec![Spur {
            db: -3.0,
            pan: 0.4,
            ..Spur::default()
        }];
        let mit = |clips: Vec<Clip>| Auftrag {
            tempo,
            abtastrate: 48_000,
            clips,
            spuren: spuren.clone(),
            master_db: 0.0,
        };

        let kette = lege_ketten_zusammen(teile.iter().cloned().map(stueck).collect(), tempo);
        assert_eq!(kette.len(), 1, "drei Stücke ohne Sprung sind eine Kette");
        let auftrag = mit(kette);
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        assert!(bounce.spitze > 0.02, "Spitze {}", bounce.spitze);
        let liste = baue(&auftrag).unwrap();
        assert_eq!(liste.clips.len(), 1, "der Spieler sieht einen Clip");
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        assert_eq!(liste.frames, bounce.frames, "beide sehen dasselbe Ende");
        for block in [128usize, 480, 1_000, 1_024] {
            let mut zusammen = vec![0.0f32; liste.frames * 2];
            let mut fenster = vec![0.0f32; block * 2];
            let mut ketten = baue_ketten(&liste);
            let mut ab = 0;
            while ab < liste.frames {
                let len = block.min(liste.frames - ab);
                rendere_fenster(&liste, &quellen, ab, &mut fenster[..len * 2], &mut ketten);
                zusammen[ab * 2..(ab + len) * 2].copy_from_slice(&fenster[..len * 2]);
                ab += len;
            }
            let abweichend = zusammen
                .iter()
                .zip(&bounce.pcm)
                .position(|(x, y)| x.to_bits() != y.to_bits());
            assert_eq!(
                abweichend, None,
                "Block {block}: erste Abweichung bei Sample {abweichend:?}"
            );
        }

        // Der Bounce der Kette ist der ganze Clip.
        let ganz = crate::schnitt::rendere(&mit(vec![teil(start, ende)])).unwrap();
        assert_eq!(bounce.frames, ganz.frames);
        let groesste = bounce
            .pcm
            .iter()
            .zip(&ganz.pcm)
            .map(|(x, y)| f64::from((x - y).abs()))
            .fold(0.0, f64::max);
        assert!(groesste <= 1e-6, "die Kette weicht um {groesste} ab");

        // Kontrolle: Ohne Beschreibung bleiben es drei Clips, und das Loch an den Nähten ist da.
        let unbeschrieben = lege_ketten_zusammen(
            teile
                .iter()
                .cloned()
                .map(|clip| Stueck {
                    clip,
                    beschreibung: None,
                })
                .collect(),
            tempo,
        );
        assert_eq!(
            unbeschrieben.len(),
            3,
            "ohne Beschreibung bleibt jedes Stück"
        );
        let einzeln = crate::schnitt::rendere(&mit(unbeschrieben)).unwrap();
        assert!(
            einzeln
                .pcm
                .iter()
                .zip(&ganz.pcm)
                .any(|(x, y)| (x - y).abs() > 1e-3),
            "ohne die Kette weicht der Bounce vom ganzen Clip ab"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ein Fenster hinter dem Ende ist Stille, ein leeres Fenster tut nichts.
    #[test]
    fn fenster_ausserhalb_ist_stille() {
        let liste = baue(&auftrag(vec![clip(0.0, 1.0, 0)], vec![Spur::default()])).unwrap();
        // Drei Sekunden Quelle: `clip()` beginnt bei 1,5 s in der Quelle, und
        // eine kuerzere Quelle waere hinter ihrem Ende - also Stille, und der
        // Test unten prueft dann nicht, was er pruefen soll.
        let puffer = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![0.5; 48_000 * 3 * 2].into_boxed_slice(),
            2,
            48_000,
            48_000 * 3,
        ));
        let quellen = vec![Quelle::binde(&liste.clips[0], puffer, 48_000)];
        let mut ziel = vec![1.0f32; 64];
        rendere_fenster(
            &liste,
            &quellen,
            liste.frames + 10,
            &mut ziel,
            &mut baue_ketten(&liste),
        );
        assert!(ziel.iter().all(|v| *v == 0.0), "hinter dem Ende: Stille");
        let mut leer: Vec<f32> = Vec::new();
        rendere_fenster(&liste, &quellen, 0, &mut leer, &mut baue_ketten(&liste));
        assert!(leer.is_empty());
        // Und innerhalb klingt es.
        let mut ziel = vec![0.0f32; 64];
        rendere_fenster(
            &liste,
            &quellen,
            10_000,
            &mut ziel,
            &mut baue_ketten(&liste),
        );
        assert!(ziel.iter().any(|v| *v != 0.0));
    }

    fn clip(start_takt: f64, laenge_takte: f64, spur: usize) -> Clip {
        Clip {
            pfad: PathBuf::from("C:/musik/a.wav"),
            start_takt,
            laenge_takte,
            quelle_start_s: 1.5,
            gain: 0.5,
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        }
    }

    fn auftrag(clips: Vec<Clip>, spuren: Vec<Spur>) -> Auftrag {
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips,
            spuren,
            master_db: 0.0,
        }
    }

    /// Bei 120 bpm und 48 kHz ist ein Takt 96 000 Frames — dieselbe Zahl,
    /// mit der der Bounce rechnet.
    #[test]
    fn takte_werden_frames() {
        let l = baue(&auftrag(vec![clip(1.0, 2.0, 0)], vec![Spur::default()])).unwrap();
        assert_eq!(l.je_takt, 96_000.0);
        assert_eq!(l.frames, 288_000, "Ende bei Takt 3");
        let c = &l.clips[0];
        assert_eq!(c.start, 96_000);
        assert_eq!(c.laenge, 192_000);
        assert_eq!(c.quelle_start_s, 1.5, "Sekunden bleiben Sekunden");
        // Die 5-ms-Hülle als Boden: 240 Frames bei 48 kHz.
        assert_eq!((c.ein.n, c.aus.n), (240, 240));
        // Hin und zurück.
        assert_eq!(l.takt(96_000), 1.0);
        assert_eq!(l.frame(1.0), 96_000);
        assert_eq!(l.frame(99.0), l.frames, "hinter dem Ende wird geklemmt");
        assert_eq!(l.frame(-3.0), 0, "vor dem Anfang auch");
    }

    /// Der Intervallbaum findet nur Überschneidungen und liefert sie in derselben
    /// Clipreihenfolge wie der lineare Pfad. Dadurch darf der Renderer die Gesamtlänge
    /// der Liste aus seinen Blockkosten entfernen, ohne die Gleitkomma-Summierung
    /// umzubauen.
    #[test]
    fn aktivindex_findet_nur_das_fenster_in_originalreihenfolge() {
        let l = baue(&auftrag(
            vec![
                clip(2.0, 2.0, 0),
                clip(0.0, 2.0, 0),
                clip(1.0, 2.0, 0),
                clip(20.0, 1.0, 0),
            ],
            vec![Spur::default()],
        ))
        .unwrap();
        let index = Aktivindex::neu(&l.clips);
        let mut aktive = Vec::new();
        index.aktive(l.frame(1.5), 64, &mut aktive);
        assert_eq!(aktive, vec![1, 2], "Eingabereihenfolge, nicht Baumordnung");

        index.aktive(l.frame(10.0), 64, &mut aktive);
        assert!(
            aktive.is_empty(),
            "Lücke darf keine historischen Clips liefern"
        );
        index.aktive(l.frame(20.0), 64, &mut aktive);
        assert_eq!(aktive, vec![3]);
    }

    #[test]
    fn aktivindex_rendert_bitgleich_zum_linearen_pfad() {
        let l = baue(&auftrag(
            vec![clip(2.0, 2.0, 0), clip(0.0, 2.0, 0), clip(1.0, 2.0, 0)],
            vec![Spur::default()],
        ))
        .unwrap();
        let puffer = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
            vec![0.25; 48_000 * 8 * 2].into_boxed_slice(),
            2,
            48_000,
            48_000 * 8,
        ));
        let quellen: Vec<_> = l
            .clips
            .iter()
            .map(|c| Quelle::binde(c, puffer.clone(), 48_000))
            .collect();
        let ab = l.frame(1.5);
        let mut linear = vec![0.0; 2_048 * 2];
        let mut indexiert = vec![0.0; 2_048 * 2];
        rendere_fenster(&l, &quellen, ab, &mut linear, &mut baue_ketten(&l));
        let index = Aktivindex::neu(&l.clips);
        let mut aktive = Vec::new();
        index.aktive(ab, 2_048, &mut aktive);
        let vorhalte: Vec<Vec<RessourcenLeihe<PcmBlock>>> =
            (0..quellen.len()).map(|_| Vec::new()).collect();
        rendere_fenster_vorgehalten(
            &l,
            &quellen,
            &aktive,
            &vorhalte,
            ab,
            &mut indexiert,
            &mut baue_ketten(&l),
        );
        assert_eq!(
            linear.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            indexiert.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
    }

    /// Clip-Pegel mal Spur-Pegel, einmal — und das Panorama daneben.
    #[test]
    fn pegel_und_panorama_sind_fertig_gerechnet() {
        let spur = Spur {
            db: -6.0,
            pan: -1.0,
            ..Spur::default()
        };
        let l = baue(&auftrag(vec![clip(0.0, 1.0, 0)], vec![spur])).unwrap();
        let c = &l.clips[0];
        let erwartet = 0.5 * db_zu_linear_bounce(-6.0);
        assert!((c.gain - erwartet).abs() < 1e-6, "{} != {erwartet}", c.gain);
        let (gl, gr) = pan_gains(-1.0);
        assert_eq!((c.gl, c.gr), (gl, gr), "hart links: rechts ist leise");
        assert!(c.gl > c.gr);
    }

    /// Eingefroren im Abspielkopf: Die Liste der eingefrorenen Spur trägt die neutrale Stufe
    /// und keine Kette (und das Original mit seiner Stufe zum Vergleich); das Fenster klingt Bit
    /// für Bit wie der Bounce — und, abseits der 5-ms-Hüllen, wie das Original mit seiner Stufe:
    /// gleicher Pegel vor und nach dem Einfrieren, mit Panorama ungleich Mitte. Mute gilt, der
    /// Faderfuss nicht.
    #[test]
    fn eingefroren_klingt_im_abspielkopf_wie_im_bounce_und_wie_das_original() {
        let ordner = tempordner("eingefroren");
        let rate = 48_000u32;
        let quelle = rampe(&ordner, "q.wav", 48_000, rate);
        let stufe = Spur {
            db: -6.0,
            pan: 0.5,
            ..Spur::default()
        };
        let mk = |pfad: PathBuf, spur: Spur| Auftrag {
            tempo: 120.0,
            abtastrate: rate,
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: 0.5,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren: vec![spur],
            master_db: 0.0,
        };
        let roh = crate::schnitt::rendere(&mk(quelle, stufe)).unwrap();
        // Der Stem: das Ergebnis der Spur mit ihrer Stufe, als Datei.
        let stem = ordner.join("stem.wav");
        {
            let mut w = crate::aufnahme::WavSchreiber::neu(&stem, rate, 2).unwrap();
            w.schreibe(&roh.pcm).unwrap();
            w.sichere().unwrap();
        }
        let gefroren_spur = Spur {
            eingefroren: true,
            ..stufe
        };
        let gefroren = mk(stem.clone(), gefroren_spur);
        let liste = baue(&gefroren).unwrap();
        let c = &liste.clips[0];
        assert_eq!(
            (c.gain, c.gl, c.gr),
            (1.0, 1.0, 1.0),
            "eingefroren: die neutrale Stufe"
        );
        assert!(liste.ketten[0].umgangen(), "und keine Kette");
        // Kontrolle: Ohne das Feld trägt dieselbe Liste die Stufe ein zweites Mal.
        let doppelt = baue(&mk(stem.clone(), stufe)).unwrap();
        assert!(
            doppelt.clips[0].gain < 0.6 && doppelt.clips[0].gl != 1.0,
            "das Maß muss die Stufe sehen: {:?}",
            (doppelt.clips[0].gain, doppelt.clips[0].gl)
        );
        // Das Fenster klingt wie der Bounce, Bit für Bit …
        let bounce = crate::schnitt::rendere(&gefroren).unwrap();
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                Quelle::binde(c, puffer, rate)
            })
            .collect();
        let mut ziel = vec![0.0f32; liste.frames * 2];
        rendere_fenster(&liste, &quellen, 0, &mut ziel, &mut baue_ketten(&liste));
        let abweichend = ziel
            .iter()
            .zip(&bounce.pcm)
            .position(|(a, b)| a.to_bits() != b.to_bits());
        assert_eq!(abweichend, None, "Fenster und Bounce weichen ab");
        // … und wie das Original mit seiner Stufe (abseits der Hüllen der Clipkanten).
        let schlimmster = (2 * 480..roh.pcm.len() - 2 * 480)
            .map(|i| (ziel[i] - roh.pcm[i]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            schlimmster < 1e-6,
            "eingefroren klingt im Abspielkopf anders: {schlimmster:.2e}"
        );
        // Mute gilt; der Faderfuss nicht (die Spur klingt weiter).
        let stumm = Spur {
            stumm: true,
            ..gefroren_spur
        };
        assert!(
            baue(&mk(stem.clone(), stumm)).unwrap().clips.is_empty(),
            "Mute gilt auf einer eingefrorenen Spur"
        );
        let fuss = Spur {
            db: -60.0,
            ..gefroren_spur
        };
        assert_eq!(
            baue(&mk(stem.clone(), fuss)).unwrap().clips.len(),
            1,
            "der Faderfuss macht eine eingefrorene Spur nicht stumm"
        );
        assert!(
            baue(&mk(stem, Spur { db: -60.0, ..stufe }))
                .unwrap()
                .clips
                .is_empty(),
            "Kontrolle: ohne `eingefroren` schweigt der Fader am Fuss"
        );
    }

    /// Stumme und solo-verdrängte Clips fliegen raus — und ein Auftrag, in dem nichts
    /// klingt, ist Stille statt Fehler. Das ist der eine Punkt, in dem Spieler und
    /// Bounce sich unterscheiden.
    #[test]
    fn stumm_und_solo_wie_im_bounce() {
        let stumm = Spur {
            stumm: true,
            ..Spur::default()
        };
        let solo = Spur {
            solo: true,
            ..Spur::default()
        };
        // Spur 0 stumm, Spur 1 solo, Spur 2 normal: nur Spur 1 klingt.
        let l = baue(&auftrag(
            vec![clip(0.0, 1.0, 0), clip(0.0, 1.0, 1), clip(0.0, 1.0, 2)],
            vec![stumm, solo, Spur::default()],
        ))
        .unwrap();
        assert_eq!(l.clips.len(), 1);
        assert_eq!(l.clips[0].start, 0);
        // Kontrolle: ohne Solo klingen zwei.
        let l = baue(&auftrag(
            vec![clip(0.0, 1.0, 0), clip(0.0, 1.0, 1), clip(0.0, 1.0, 2)],
            vec![stumm, Spur::default(), Spur::default()],
        ))
        .unwrap();
        assert_eq!(l.clips.len(), 2);
        // Alles stumm: eine Fläche ohne klingenden Clip - aber in voller
        // Länge, damit der Kopf durch die Stille weiterläuft, statt
        // stehenzubleiben. Der Bounce weist denselben Auftrag weiter ab
        // (`schnitt::rendere`, geprüft in `schnitt.rs`).
        let l = baue(&auftrag(vec![clip(0.0, 1.0, 0)], vec![stumm])).unwrap();
        assert!(l.clips.is_empty(), "{:?}", l.clips);
        assert_eq!(l.frames, samples_je_takt(120.0, 48_000).unwrap() as usize);
        // Und was dabei herauskommt, ist wirklich Stille.
        let mut ziel = vec![7.0f32; 64];
        rendere_fenster(&l, &[], 0, &mut ziel, &mut baue_ketten(&l));
        assert!(ziel.iter().all(|x| *x == 0.0));
        // Kontrolle: derselbe Clip auf einer hörbaren Spur klingt sehr wohl.
        let l = baue(&auftrag(vec![clip(0.0, 1.0, 0)], vec![Spur::default()])).unwrap();
        assert_eq!(l.clips.len(), 1);
    }

    /// Die drei anderen Prüfungen des Bounce, in seiner Reihenfolge.
    #[test]
    fn dieselben_fehler_wie_der_bounce() {
        assert!(matches!(
            baue(&auftrag(vec![], vec![])).unwrap_err(),
            SchnittFehler::Leer
        ));
        let mut a = auftrag(vec![clip(0.0, 1.0, 0)], vec![Spur::default()]);
        a.tempo = 0.0;
        assert!(matches!(baue(&a).unwrap_err(), SchnittFehler::Tempo(_)));
        let a = auftrag(vec![clip(0.0, 1_000_000.0, 0)], vec![Spur::default()]);
        assert!(matches!(
            baue(&a).unwrap_err(),
            SchnittFehler::ZuLang { .. }
        ));
    }

    /// Eine gesetzte Blende wird zur Kante — und zwei Kanten, die sich
    /// kreuzen würden, werden gestaucht, sodass `ein + aus <= laenge` gilt.
    #[test]
    fn blenden_werden_kanten_und_kreuzen_sich_nie() {
        let mut c = clip(0.0, 1.0, 0);
        c.einblend_takte = 0.25; // 24 000 Frames
        let l = baue(&auftrag(vec![c.clone()], vec![Spur::default()])).unwrap();
        assert_eq!(l.clips[0].ein.n, 24_000);
        assert_eq!(l.clips[0].aus.n, 240, "die andere Kante bleibt der Boden");

        c.einblend_takte = 0.75;
        c.ausblend_takte = 0.75; // zusammen 1,5 Takte auf einem Takt Clip
        let l = baue(&auftrag(vec![c], vec![Spur::default()])).unwrap();
        let k = &l.clips[0];
        assert!(
            k.ein.n + k.aus.n <= k.laenge,
            "{} + {} > {}",
            k.ein.n,
            k.aus.n,
            k.laenge
        );
        assert!(
            k.ein.n > 240 && k.aus.n > 240,
            "beide gestaucht, nicht gestrichen"
        );
    }

    /// Ein Clip, der über das Ende der Fläche hinausragen würde, kann es
    /// nicht: Das Ende ist der letzte Clip. Aber ein Clip, der ganz vor dem
    /// Anfang liegt, ist leer.
    #[test]
    fn leere_clips_fallen_weg() {
        let l = baue(&auftrag(
            vec![clip(0.0, 0.0, 0), clip(2.0, 1.0, 0)],
            vec![Spur::default()],
        ))
        .unwrap();
        assert_eq!(l.clips.len(), 1, "der Clip der Länge 0 ist kein Clip");
        assert_eq!(l.frames, 288_000);
    }

    // ── Die Spurkette

    /// Eine Flaeche mit zwei Spuren und einem 60-Hz-Sinus je Spur.
    ///
    /// Die Probe kennt ihren Ton und misst ihn nicht erst: 60 Hz liegen im Tiefband
    /// des Isolators (Trennung bei 250 Hz), ein Kill dort ist also gross und eindeutig.
    fn kettenflaeche(ordner: &std::path::Path, kette: crate::schnitt_kette::Kette) -> Auftrag {
        let a = sinus(ordner, "k-a.wav", 60.0, 96_000, 48_000);
        let b = sinus(ordner, "k-b.wav", 60.0, 96_000, 48_000);
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![
                Clip {
                    pfad: a,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 0.5,
                    spur: 0,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
                Clip {
                    pfad: b,
                    start_takt: 0.0,
                    laenge_takte: 1.0,
                    quelle_start_s: 0.0,
                    gain: 0.5,
                    spur: 1,
                    einblend_takte: 0.0,
                    ausblend_takte: 0.0,
                    einblend_kurve: None,
                    ausblend_kurve: None,
                    dehnung: 1.0,

                    lokaler_warp: None,
                },
            ],
            spuren: vec![
                Spur {
                    kette,
                    ..Spur::default()
                },
                Spur::default(),
            ],
            master_db: 0.0,
        }
    }

    /// Ein Sinus als Stereo-WAV — beide Kanaele gleich.
    fn sinus(ordner: &std::path::Path, name: &str, hz: f64, frames: usize, rate: u32) -> PathBuf {
        let pfad = ordner.join(name);
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let v = (std::f64::consts::TAU * hz * n as f64 / f64::from(rate)).sin() as f32 * 0.5;
            pcm.push(v);
            pcm.push(v);
        }
        let mut w = crate::aufnahme::WavSchreiber::neu(&pfad, rate, 2).unwrap();
        w.schreibe(&pcm).unwrap();
        w.sichere().unwrap();
        pfad
    }

    /// Setzt die Fenster einer Flaeche ab `von` zusammen — in krummen
    /// Bloecken, deren Grenzen nirgends mit einer Clipkante zusammenfallen.
    fn zusammengesetzt(auftrag: &Auftrag, von: usize) -> Vec<f32> {
        let liste = baue(auftrag).unwrap();
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        let mut ketten = baue_ketten(&liste);
        const BLOCK: usize = 1_000;
        let mut zusammen = vec![0.0f32; (liste.frames - von) * 2];
        let mut fenster = vec![0.0f32; BLOCK * 2];
        let mut ab = von;
        while ab < liste.frames {
            let len = BLOCK.min(liste.frames - ab);
            rendere_fenster(&liste, &quellen, ab, &mut fenster[..len * 2], &mut ketten);
            zusammen[(ab - von) * 2..(ab - von + len) * 2].copy_from_slice(&fenster[..len * 2]);
            ab += len;
        }
        zusammen
    }

    /// Eine neutrale Kette wird uebersprungen; ein einziger Schnitt schaltet sie ein.
    #[test]
    fn eine_neutrale_kette_klingt_wie_bisher() {
        let ordner = tempordner("kette-neutral");
        let ohne = kettenflaeche(&ordner, crate::schnitt_kette::Kette::default());
        let ruhig = crate::schnitt::rendere(&ohne).unwrap();
        assert!(ruhig.spitze > 0.05, "Spitze {}", ruhig.spitze);

        // Dieselbe Flaeche, aber die Kette ausdruecklich neutral gestellt -
        // Filter in der Totzone, alle drei Baender in der Mitte.
        let neutral = kettenflaeche(
            &ordner,
            crate::schnitt_kette::Kette {
                baender: [0.5; 3],
                filter: 0.01,
                ..crate::schnitt_kette::Kette::default()
            },
        );
        let gleich = crate::schnitt::rendere(&neutral).unwrap();
        assert_eq!(
            ruhig
                .pcm
                .iter()
                .zip(&gleich.pcm)
                .position(|(x, y)| x.to_bits() != y.to_bits()),
            None,
            "eine neutrale Kette hat den Klang veraendert"
        );

        // Kontrolle: Ein Schnitt reicht, damit der Vergleich faellt.
        let mit = kettenflaeche(
            &ordner,
            crate::schnitt_kette::Kette {
                baender: [0.0, 0.5, 0.5],
                ..crate::schnitt_kette::Kette::default()
            },
        );
        let anders = crate::schnitt::rendere(&mit).unwrap();
        assert!(
            anders
                .pcm
                .iter()
                .zip(&ruhig.pcm)
                .any(|(x, y)| (x - y).abs() > 1e-4),
            "der Tiefband-Kill war nicht zu hoeren"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Auch MIT Kette rechnen Spieler und Bounce dasselbe — Bit fuer Bit.
    ///
    /// Der Zustand der Kette wandert ueber die Fenstergrenze; beide Pfade
    /// summieren in derselben verabredeten Reihenfolge. Faellt dieser Test,
    /// ist eine der beiden Reihenfolgen gewandert.
    #[test]
    fn fenster_klingt_wie_der_bounce_mit_kette() {
        let ordner = tempordner("kette-bounce");
        let auftrag = kettenflaeche(
            &ordner,
            crate::schnitt_kette::Kette {
                baender: [0.0, 0.7, 0.5],
                filter_art: crate::audio::dsp::Filterart::Tief,
                filter: 0.2,
                resonanz: 1.5,
            },
        );
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        assert!(bounce.spitze <= 1.0 && bounce.spitze > 0.05);
        let zusammen = zusammengesetzt(&auftrag, 0);
        assert_eq!(zusammen.len(), bounce.pcm.len());
        let abweichend = zusammen
            .iter()
            .zip(&bounce.pcm)
            .position(|(x, y)| x.to_bits() != y.to_bits());
        assert_eq!(
            abweichend, None,
            "erste Abweichung bei Sample {abweichend:?}"
        );

        // Kontrolle: Ohne Kette klingt es anders.
        let flach = kettenflaeche(&ordner, crate::schnitt_kette::Kette::default());
        let ohne = crate::schnitt::rendere(&flach).unwrap();
        assert!(
            ohne.pcm
                .iter()
                .zip(&bounce.pcm)
                .any(|(x, y)| (x - y).abs() > 1e-4),
            "die Kette hat gar nicht gewirkt"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Der Vorlauf ersetzt die Zustandsfreiheit.
    ///
    /// Ein Sprung mitten in die Flaeche mit 200 ms Vorlauf trifft den Bounce
    /// derselben Stelle auf besser als 1e-4. Und die Kontrolle steht
    /// daneben: Ohne Vorlauf ist die Abweichung an der Nahtstelle um
    /// Groessenordnungen groesser - der Filter faengt dort kalt an.
    #[test]
    fn der_vorlauf_trifft_den_bounce() {
        let ordner = tempordner("kette-sprung");
        let auftrag = kettenflaeche(
            &ordner,
            crate::schnitt_kette::Kette {
                baender: [0.0, 0.5, 0.5],
                filter_art: crate::audio::dsp::Filterart::Tief,
                filter: 0.3,
                ..crate::schnitt_kette::Kette::default()
            },
        );
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        let liste = baue(&auftrag).unwrap();
        let quellen: Vec<Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        let vorlauf = crate::schnitt_kette::vorlauf_frames(auftrag.abtastrate);
        assert_eq!(vorlauf, 9_600, "200 ms bei 48 kHz");
        let ziel = liste.frames / 2;
        assert!(ziel > vorlauf, "der Sprung muss hinter den Vorlauf passen");

        // Mit Vorlauf: erst 200 ms vor dem Ziel rechnen und wegwerfen.
        let messe = |mit_vorlauf: bool| -> f32 {
            let mut ketten = baue_ketten(&liste);
            assert!(!ketten.leer(), "die Probe misst eine Flaeche ohne Kette");
            let mut kratz = vec![0.0f32; 1_000 * 2];
            if mit_vorlauf {
                let mut ab = ziel - vorlauf;
                while ab < ziel {
                    let len = 1_000.min(ziel - ab);
                    rendere_fenster(&liste, &quellen, ab, &mut kratz[..len * 2], &mut ketten);
                    ab += len;
                }
            }
            // Und jetzt das Fenster, das gemessen wird: 1000 Frames ab `ziel`.
            rendere_fenster(&liste, &quellen, ziel, &mut kratz, &mut ketten);
            let mut groesste = 0.0f32;
            for (x, y) in kratz.iter().zip(&bounce.pcm[ziel * 2..]) {
                let d = (x - y).abs();
                if d > groesste {
                    groesste = d;
                }
            }
            groesste
        };
        let mit = messe(true);
        let ohne = messe(false);
        assert!(mit < 1e-4, "mit Vorlauf weicht es um {mit} ab");
        assert!(
            ohne > mit * 10.0,
            "ohne Vorlauf {ohne}, mit {mit} - die Kontrolle misst nichts"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Bereichsstart an gedehnten Quellen benutzt denselben vorgewärmten Klangauftrag.
    #[test]
    fn der_vorlauf_eines_gedehnten_clips_trifft_den_bounce() {
        let ordner = tempordner("kette-sprung-gedehnt");
        for dehnung in [0.92, 1.08] {
            let mut auftrag = kettenflaeche(
                &ordner,
                crate::schnitt_kette::Kette {
                    baender: [0.0, 0.5, 0.5],
                    filter_art: crate::audio::dsp::Filterart::Tief,
                    filter: 0.3,
                    ..crate::schnitt_kette::Kette::default()
                },
            );
            for clip in &mut auftrag.clips {
                clip.dehnung = dehnung;
            }
            let bounce = crate::schnitt::rendere(&auftrag).unwrap();
            let liste = baue(&auftrag).unwrap();
            let quellen: Vec<Quelle> = liste
                .clips
                .iter()
                .map(|c| {
                    let roh = crate::decode::lade(&c.pfad).unwrap();
                    let puffer = std::sync::Arc::new(crate::schnitt_warp::dehne(&roh, c.dehnung));
                    Quelle::binde(c, puffer, auftrag.abtastrate)
                })
                .collect();
            let vorlauf = crate::schnitt_kette::vorlauf_frames(auftrag.abtastrate);
            assert_eq!(vorlauf, 9_600, "200 ms bei 48 kHz");
            let ziel = liste.frames / 2;
            assert!(ziel > vorlauf, "der Sprung muss hinter den Vorlauf passen");

            // Mit Vorlauf: erst 200 ms vor dem Ziel rechnen und wegwerfen.
            let messe = |mit_vorlauf: bool| -> f32 {
                let mut ketten = baue_ketten(&liste);
                assert!(!ketten.leer(), "die Probe misst eine Flaeche ohne Kette");
                let mut kratz = vec![0.0f32; 1_000 * 2];
                if mit_vorlauf {
                    let mut ab = ziel - vorlauf;
                    while ab < ziel {
                        let len = 1_000.min(ziel - ab);
                        rendere_fenster(&liste, &quellen, ab, &mut kratz[..len * 2], &mut ketten);
                        ab += len;
                    }
                }
                // Und jetzt das Fenster, das gemessen wird: 1000 Frames ab `ziel`.
                rendere_fenster(&liste, &quellen, ziel, &mut kratz, &mut ketten);
                let mut groesste = 0.0f32;
                for (x, y) in kratz.iter().zip(&bounce.pcm[ziel * 2..]) {
                    let d = (x - y).abs();
                    if d > groesste {
                        groesste = d;
                    }
                }
                groesste
            };
            let mit = messe(true);
            let ohne = messe(false);
            assert!(mit < 1e-4, "mit Vorlauf weicht es um {mit} ab");
            assert!(
                ohne > mit * 10.0,
                "ohne Vorlauf {ohne}, mit {mit} - die Kontrolle misst nichts"
            );
        }
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Was acht aktive Ketten je Fenster kosten — gemessen, nicht geschaetzt.
    ///
    /// Keine scharfe Schranke. Ein Testrechner ist kein Messplatz.
    #[test]
    fn acht_ketten_kosten_wenig_je_fenster() {
        let kette = crate::schnitt_kette::Kette {
            baender: [0.2, 0.6, 0.8],
            filter_art: crate::audio::dsp::Filterart::Tief,
            filter: 0.4,
            resonanz: 1.5,
        };
        let mut ketten = crate::schnitt_kette::Ketten::neu(&[kette; 8], 48_000, 2_048);
        assert_eq!(ketten.spuren().count(), 8);
        let (zuege, kratz) = ketten.teile(2_048);
        for v in kratz.iter_mut() {
            *v = 0.25;
        }
        // - Das schnellste der fuenf Fenster ist das am wenigsten gestoerte: Es misst die
        //   Kette, nicht den Nachbarn.
        const FENSTER: usize = 5;
        const RUNDEN: usize = 4;
        let mut summe = 0.0f32;
        let mut bestes = f64::INFINITY;
        for _ in 0..FENSTER {
            let start = std::time::Instant::now();
            for _ in 0..RUNDEN {
                for (_, zug) in zuege.iter_mut() {
                    for n in 0..2_048 {
                        let (l, r) = zug.schritt(kratz[n * 2], kratz[n * 2 + 1]);
                        summe += l + r;
                    }
                }
                // Einmal je Runde, damit der Optimierer die Schleife nicht
                // wegwirft - und nicht je Sample, sonst misst man `black_box`.
                std::hint::black_box(summe);
            }
            bestes = bestes.min(start.elapsed().as_secs_f64() * 1000.0 / RUNDEN as f64);
        }
        let je_fenster = bestes;
        println!("acht Ketten je Fenster (2048 Frames): {je_fenster:.3} ms (bestes von {FENSTER})");
        // Der Deckel haengt am Bau. Mit `--release` muss ein Block weit unter seiner
        // Spielzeit bleiben, hier unter einem Viertel.
        let deckel = if cfg!(debug_assertions) {
            42.7
        } else {
            42.7 / 4.0
        };
        assert!(
            je_fenster < deckel,
            "acht Ketten brauchen {je_fenster:.3} ms je Block von 42,7 ms (Deckel {deckel:.1} ms)"
        );
    }

    /// 1. Metamorphe Probe: Ein Frame, der hinter dem Clip an die Quelle angehängt wird, darf den Clip nicht
    ///    ändern (Bit für Bit, 12 ms = 576 Frames).
    /// 2. Der letzte Frame klingt (nicht null, in der Größenordnung `Quelle · 0,5 · Hülle`).
    /// 3. Kontrollfall ungleiche Rate (44,1 gegen 48 kHz, der Kernpfad): Auch dort klingt der letzte Ausgabeframe,
    ///    dessen Quellstelle im letzten Quellframe liegt (hinter dem Ende ist Stille, davor der Kern); Bounce und
    ///    Spieler halten Bit für Bit zusammen.
    #[test]
    fn der_letzte_gueltige_quellframe_klingt_in_bounce_und_spieler() {
        let ordner = tempordner("letzter-frame");
        // Eine Rampe, kein Frame null: jeder Frame trägt einen eigenen Wert (0,1 bis 0,75), nichts klemmt.
        let schreibe = |name: &str, frames: usize, rate: u32| -> PathBuf {
            let pfad = ordner.join(name);
            let mut pcm = Vec::with_capacity(frames * 2);
            for n in 0..frames {
                let v = 0.1 + 0.8 * (n as f32 / 1_000.0);
                pcm.push(v);
                pcm.push(-v);
            }
            let mut w = crate::aufnahme::WavSchreiber::neu(&pfad, rate, 2).unwrap();
            w.schreibe(&pcm).unwrap();
            w.sichere().unwrap();
            pfad
        };
        // 12 ms bei 48 kHz: Ein Takt sind bei 120 bpm 96 000 Frames, 0,006 Takte also 576.
        let wunsch = |pfad: PathBuf| Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: 0.006,
                quelle_start_s: 0.0,
                gain: 0.5,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren: vec![Spur::default()],
            master_db: 0.0,
        };
        // Beide Wege über die ganze Länge: der Bounce und das Fenster des Spielers.
        let beide = |pfad: &std::path::Path| -> (Vec<f32>, Vec<f32>) {
            let auftrag = wunsch(pfad.to_path_buf());
            let bounce = crate::schnitt::rendere(&auftrag).expect("der Bounce").pcm;
            let liste = baue(&auftrag).expect("die Liste");
            let puffer = std::sync::Arc::new(crate::decode::lade(pfad).expect("die Quelle"));
            let quellen: Vec<Quelle> = liste
                .clips
                .iter()
                .map(|c| Quelle::binde(c, std::sync::Arc::clone(&puffer), auftrag.abtastrate))
                .collect();
            let mut fenster = vec![0.0f32; liste.frames * 2];
            rendere_fenster(&liste, &quellen, 0, &mut fenster, &mut baue_ketten(&liste));
            (bounce, fenster)
        };
        let gleich = |x: &[f32], y: &[f32]| -> Option<usize> {
            x.iter()
                .zip(y)
                .position(|(p, q)| p.to_bits() != q.to_bits())
        };
        let ende = 576 * 2;
        let letzter = ende - 2; // der linke Kanal des letzten Frames

        let kurz = schreibe("kurz.wav", 576, 48_000);
        let lang = schreibe("lang.wav", 576 + 64, 48_000);
        let (b_kurz, s_kurz) = beide(&kurz);
        let (b_lang, s_lang) = beide(&lang);
        assert!(
            b_kurz.len() >= ende && s_kurz.len() >= ende,
            "der Clip ist 576 Frames lang"
        );

        // 2. Der letzte Frame klingt: 0,5 (Clip) mal Quelle (0,56) mal Hülle (1/240) mal Panorama, etwa 1,2e-3.
        let wert = b_kurz[letzter];
        assert!(
            (1.0e-4..3.0e-3).contains(&wert),
            "der letzte Frame des Bounce klingt nicht (Wert {wert:e}, erwartet etwa 1,2e-3)"
        );
        // 1. Metamorphe Probe: ein angehängter Quellframe ändert den Clip nicht.
        assert_eq!(
            gleich(&b_kurz[..ende], &b_lang[..ende]),
            None,
            "Bounce: ein hinter dem Clip angehängter Quellframe ändert den Clip"
        );
        assert_eq!(
            gleich(&s_kurz[..ende], &s_lang[..ende]),
            None,
            "Spieler: ein hinter dem Clip angehängter Quellframe ändert den Clip"
        );
        assert_eq!(
            gleich(&b_kurz[..ende], &s_kurz[..ende]),
            None,
            "Bounce und Spieler halten zusammen"
        );

        crate::schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(true));
        let (b_alt, s_alt) = beide(&kurz);
        let (b_alt_lang, s_alt_lang) = beide(&lang);
        crate::schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(false));
        assert_eq!(
            b_alt[letzter], 0.0,
            "der Mutant verwirft den letzten Frame des Bounce"
        );
        assert_eq!(
            s_alt[letzter], 0.0,
            "der Mutant verwirft den letzten Frame des Spielers"
        );
        assert!(
            gleich(&b_alt[..ende], &b_alt_lang[..ende]).is_some(),
            "Kontrolle Bounce: Die metamorphe Probe sieht den Mutanten nicht"
        );
        assert!(
            gleich(&s_alt[..ende], &s_alt_lang[..ende]).is_some(),
            "Kontrolle Spieler: Die metamorphe Probe sieht den Mutanten nicht"
        );

        // Kontrollfall ungleiche Rate: 529 Frames bei 44,1 kHz sind 575,8 Frames bei 48 kHz; die Quellstelle
        // des Ausgabeframes 575 ist 528,28 — der letzte Quellframe (528).
        let k44 = schreibe("k44.wav", 529, 44_100);
        let (b44, s44) = beide(&k44);
        assert_eq!(
            gleich(&b44[..ende], &s44[..ende]),
            None,
            "Kernpfad: Bounce und Spieler halten zusammen"
        );
        assert!(
            b44[letzter].abs() > 1.0e-5,
            "Kernpfad: Der letzte Ausgabeframe, dessen Quellstelle im letzten Quellframe liegt, klingt nicht ({:e})",
            b44[letzter]
        );
        crate::schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(true));
        let (b44_alt, _) = beide(&k44);
        crate::schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(false));
        assert_eq!(
            b44_alt[letzter], 0.0,
            "der Mutant verwirft den letzten Ausgabeframe auch im Kernpfad"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Auch der letzte Frame will seinen Block.
    #[test]
    fn ein_fenster_ab_dem_letzten_quellframe_fordert_dessen_block_an() {
        let ordner = tempordner("letzter-block");
        let block = u64::from(crate::ressourcen::pcm_stream::PCM_BLOCK_FRAMES);
        let pfad = rampe(&ordner, "block-plus-eins.wav", block as usize + 1, 48_000);
        let laufzeit = tokio::runtime::Builder::new_multi_thread()
            .enable_all()
            .worker_threads(2)
            .build()
            .unwrap();
        let pcm = laufzeit
            .block_on(crate::ressourcen::pcm_stream::PcmQuelle::dateifassung(pfad))
            .unwrap();
        let liste = baue(&auftrag(vec![clip(0.0, 1.0, 0)], vec![Spur::default()])).unwrap();
        let abspielclip = &liste.clips[0];
        let mut quelle = Quelle::binde_basis(abspielclip, Quellbasis::Blockweise(pcm), 48_000);
        // Die erste Quellstelle des Fensters ist der letzte Quellframe.
        quelle.quelle_start = block as f64;
        let mut ziel = Vec::new();
        quelle.benoetigte_bloecke(abspielclip, 0, 1, &mut ziel);
        assert_eq!(
            ziel,
            vec![block],
            "ein Fenster ab dem letzten Quellframe muss dessen Block anfordern"
        );
        crate::schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(true));
        quelle.benoetigte_bloecke(abspielclip, 0, 1, &mut ziel);
        crate::schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(false));
        assert!(
            ziel.is_empty(),
            "der Mutant fordert den Block nicht an: {ziel:?}"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }
    #[test]
    fn lokaler_warp_hat_dieselbe_vorschau_bereich_und_neutrale_splitquelle_wie_der_bounce() {
        use crate::schnitt::{Beschreibung, Stueck, TonhoeheModus};
        use crate::schnitt_warp::{WarpAbbildung, WarpKontext, WarpPunkt};
        let ordner = crate::testordner::Testordner::neu("lokaler-warp-gemeinsam");
        let pfad = rampe(&ordner, "quelle.wav", 96_000, 48_000);
        let map = std::sync::Arc::new(
            WarpAbbildung::neu(
                &WarpKontext {
                    punkte: vec![
                        WarpPunkt {
                            quelle_s: 0.0,
                            takt: 0.0,
                        },
                        WarpPunkt {
                            quelle_s: 1.0,
                            takt: 0.525,
                        },
                        WarpPunkt {
                            quelle_s: 2.0,
                            takt: 1.0,
                        },
                    ],

                    phase_takt: Some(0.0),
                },
                120.0,
                1.0,
            )
            .unwrap(),
        );
        let clip = Clip {
            pfad: pfad.clone(),
            start_takt: 0.0,
            laenge_takte: 1.0,
            quelle_start_s: 0.0,
            gain: 0.8,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,
            lokaler_warp: Some(map.clone()),
        };
        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            master_db: 0.0,
            clips: vec![clip.clone()],
            spuren: Vec::new(),
        };
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        let liste = baue(&auftrag).unwrap();
        let roh = crate::decode::lade(&pfad).unwrap();
        let gewarpt = std::sync::Arc::new(
            crate::schnitt_warp::dehne_lokal_mit_abbruch(&roh, &map, || false).unwrap(),
        );
        let quellen = vec![Quelle::binde(&liste.clips[0], gewarpt, 48_000)];
        let mut live = vec![0.0; liste.frames * 2];
        let mut ketten = baue_ketten(&liste);
        for ab in (0..liste.frames).step_by(128) {
            let bis = (ab + 128).min(liste.frames);
            rendere_fenster(
                &liste,
                &quellen,
                ab,
                &mut live[ab * 2..bis * 2],
                &mut ketten,
            );
        }
        assert_eq!(
            live, bounce.pcm,
            "derselbe fertige Warp und dieselben Hüllwerte"
        );
        let ausschnitt = crate::schnitt::rendere_ausschnitt(
            &auftrag,
            crate::schnitt::Wahl {
                bereich: Some(crate::schnitt::Bereich {
                    von_takt: 0.25,
                    bis_takt: 0.75,
                }),
                nur_spur: None,
            },
        )
        .unwrap();
        assert_eq!(ausschnitt.pcm, bounce.pcm[24_000 * 2..72_000 * 2]);
        let mut stuecke = Vec::new();
        for n in 0..8 {
            let mut c = clip.clone();
            c.start_takt = n as f64 / 8.0;
            c.laenge_takte = 0.125;
            c.quelle_start_s = map.quellzeit(c.start_takt * 2.0);
            stuecke.push(Stueck {
                beschreibung: Some(Beschreibung {
                    quelle_start_s: c.quelle_start_s,
                    gain: c.gain,
                    dehnung: 1.0,
                    polaritaet: false,
                    versatz_ms: 0.0,
                    tonhoehe_halbtoene: 0.0,
                    tonhoehe_modus: TonhoeheModus::Geschwindigkeit,
                }),
                clip: c,
            });
        }
        let clips = crate::schnitt::lege_ketten_zusammen(stuecke, 120.0);
        assert_eq!(
            clips.len(),
            1,
            "volle Mappergleichheit hält die neutralen Nähte zusammen"
        );
        let geteilt = Auftrag {
            clips,
            ..auftrag.clone()
        };
        assert_eq!(
            crate::schnitt::rendere(&geteilt).unwrap().pcm,
            bounce.pcm,
            "kein neuer WSOLA-Lauf und keine Anlaufhülle an der Splitnaht"
        );
        let mut ohne = auftrag;
        ohne.clips[0].lokaler_warp = None;
        assert!(
            crate::schnitt::rendere(&ohne)
                .unwrap()
                .pcm
                .iter()
                .zip(&bounce.pcm)
                .any(|(l, r)| (l - r).abs() > 0.001),
            "Kontrolle: der lokale Warp ist hörwirksam"
        );
    }
}
