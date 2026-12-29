//! Lange Exporte: feste PCM-Fenster, fortlaufende Filter und Plattenspools.
use super::stream_pcm::{BLOCK_FRAMES, PcmSpool};
use super::*;

const QUELLFENSTER_BYTES: usize = 8 * 1024 * 1024;

/// Höchstens so viel halten die dekodierten Quellblöcke eines Renderlaufs ([`Blockspeicher`]) —
/// weniger, wenn das Exportbudget weniger übrig lässt; mindestens ein Block.
const BLOCKSPEICHER_MAX_BYTES: u64 = 32 * 1024 * 1024;

/// Die zuletzt dekodierten Quellblöcke eines Renderlaufs.
///
/// Mehrere Clips derselben Quelle an derselben Stelle teilen sich die Blöcke.
///
/// Ein LRU mit Deckel statt eines Speichers je Clip: So wächst der Bedarf nicht mit der Zahl
/// gleichzeitig klingender Clips, und ein knappes Budget macht den Lauf langsamer, nie unmöglich.
struct Blockspeicher {
    bloecke: std::collections::VecDeque<(PathBuf, crate::ressourcen::pcm_stream::PcmBlock)>,
    bytes: u64,
    deckel: u64,
}

impl Blockspeicher {
    fn neu(deckel: u64) -> Self {
        Self {
            bloecke: std::collections::VecDeque::new(),
            bytes: 0,
            deckel: deckel.max(crate::ressourcen::pcm_stream::PCM_BLOCK_BYTES_MAX),
        }
    }

    /// `[anfang, ende)` der Quelle als verschränktes Stereo, Block für Block kopiert: Auch mit dem
    /// kleinsten Deckel lebt neben dem Ergebnis nur der gerade benutzte Block.
    fn ausschnitt(
        &mut self,
        pfad: &Path,
        quelle: &crate::ressourcen::pcm_stream::PcmQuelle,
        anfang: u64,
        ende: u64,
        max_bytes: usize,
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, crate::ressourcen::pcm_stream::Streamfehler> {
        use crate::ressourcen::pcm_stream::{PCM_BLOCK_FRAMES, Streamfehler};
        let laenge = ende
            .checked_sub(anfang)
            .filter(|n| *n > 0)
            .ok_or(Streamfehler::UngueltigerBlock)?;
        if quelle.info().frames.is_none_or(|frames| ende > frames) {
            return Err(Streamfehler::UngueltigerBlock);
        }
        let samples = usize::try_from(laenge)
            .ok()
            .and_then(|n| n.checked_mul(2))
            .ok_or(Streamfehler::UngueltigerBlock)?;
        if samples > max_bytes / size_of::<f32>() {
            return Err(Streamfehler::UngueltigerBlock);
        }
        let mut pcm = Vec::new();
        pcm.try_reserve_exact(samples)
            .map_err(|_| Streamfehler::KeinSpeicher(samples as u64 * size_of::<f32>() as u64))?;
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut von = anfang / block * block;
        while von < ende {
            if abbruch() {
                return Err(Streamfehler::Abgebrochen);
            }
            let index = match self
                .bloecke
                .iter()
                .position(|(p, b)| b.von_frame() == von && p == pfad)
            {
                Some(i) => {
                    // Zuletzt benutzt nach hinten: Verdrängt wird von vorn.
                    let eintrag = self
                        .bloecke
                        .remove(i)
                        .ok_or(Streamfehler::UngueltigerBlock)?;
                    self.bloecke.push_back(eintrag);
                    self.bloecke.len() - 1
                }
                None => {
                    let neu = quelle.block_im_renderworker(von, abbruch)?;
                    self.bytes += neu.bytes();
                    self.bloecke.push_back((pfad.to_path_buf(), neu));
                    while self.bytes > self.deckel && self.bloecke.len() > 1 {
                        if let Some((_, alt)) = self.bloecke.pop_front() {
                            self.bytes -= alt.bytes();
                        }
                    }
                    self.bloecke.len() - 1
                }
            };
            let quellblock = &self.bloecke[index].1;
            let bis = ende.min(von + u64::from(quellblock.frames()));
            let ab = anfang.max(von);
            if bis <= ab {
                return Err(Streamfehler::UngueltigerBlock);
            }
            for frame in ab..bis {
                if frame.is_multiple_of(4_096) && abbruch() {
                    return Err(Streamfehler::Abgebrochen);
                }
                let (links, rechts) = quellblock
                    .frame(frame)
                    .ok_or(Streamfehler::UngueltigerBlock)?;
                pcm.extend_from_slice(&[links, rechts]);
            }
            von += block;
        }
        Ok(pcm)
    }
}

/// Kurze Exporte laufen über den Ganzpuffer. Ein Speicherfehler beim ganzen
/// Ergebnis wählt den Streamingweg; Quellen-/Warpbudgets gelten dort weiterhin.
pub(super) fn erforderlich(
    auftrag: &Auftrag,
    wunsch: &Exportwunsch,
    basis: &Exportbasis<'_>,
) -> bool {
    let ziel = Auftrag {
        abtastrate: wunsch.rate(auftrag),
        ..auftrag.clone()
    };
    let budget = basis.budget(
        &ziel,
        Wahl {
            bereich: wunsch.bereich,
            nur_spur: None,
        },
        wunsch,
    );
    match budget {
        Err(SchnittFehler::Speicherbudget { .. }) => true,
        Ok(b) if wunsch.mastermix.is_some() => {
            EXPORT_FESTE_RESERVE_BYTES
                + MASTERMIX_MIXER_BYTES
                + 3 * b.arbeits_frames as u64 * 8
                + u64::from(ziel.abtastrate) * 11 * 8
                > EXPORT_JOB_MAX_BYTES
        }
        _ => false,
    }
}

/// Nur PCM-Ausgaben werden ersetzt; Decoderarbeit und WSOLA bleiben gezählt. Zurück kommen die
/// Grenze je Volldecode und der Deckel des [`Blockspeicher`]s: was vom Exportbudget übrig bleibt,
/// höchstens [`BLOCKSPEICHER_MAX_BYTES`].
fn budget(
    auftrag: &Auftrag,
    basis: &Exportbasis<'_>,
    wunsch: &Exportwunsch,
) -> Result<(usize, u64), SchnittFehler> {
    let mut warp_bytes = 0u64;
    let mut voll_max = 0u64;
    if let Exportbasis::Original { masse, .. } = basis {
        let mut warps = HashSet::new();
        for c in &auftrag.clips {
            let Some(m) = masse.get(&c.pfad) else {
                continue;
            };
            if crate::schnitt_warp::dehnung_sauber(c.dehnung) == 1.0 && c.lokaler_warp.is_none() {
                continue;
            }
            let roh = m
                .frames
                .saturating_mul(u64::from(m.kanaele))
                .saturating_mul(4);
            voll_max = voll_max.max(roh);
            let schluessel = (
                c.pfad.clone(),
                crate::schnitt_warp::quellschluessel(c.dehnung, c.lokaler_warp.as_deref()),
            );
            if warps.insert(schluessel) {
                let frames = match &c.lokaler_warp {
                    Some(map) => map.ziel_frames(m.frames, m.abtastrate).map_err(|grund| {
                        SchnittFehler::Warp {
                            pfad: c.pfad.clone(),
                            grund,
                        }
                    })?,
                    None => (m.frames as f64 * crate::schnitt_warp::dehnung_sauber(c.dehnung))
                        .round() as u64,
                };
                warp_bytes = warp_bytes.saturating_add(frames.saturating_mul(8));
            }
        }
    }
    let arbeit = EXPORT_FESTE_RESERVE_BYTES
        + crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES
        + QUELLFENSTER_BYTES as u64 * 2;
    let benoetigt = arbeit
        .saturating_add(warp_bytes)
        .saturating_add(voll_max.saturating_mul(2))
        .max(EXPORT_FESTE_RESERVE_BYTES + MASTERMIX_MIXER_BYTES)
        .saturating_add(basis.herkunft_arbeit(auftrag, wunsch));
    if benoetigt > EXPORT_JOB_MAX_BYTES {
        return Err(SchnittFehler::Speicherbudget {
            benoetigt,
            erlaubt: EXPORT_JOB_MAX_BYTES,
        });
    }
    Ok((
        usize::try_from(voll_max).unwrap_or(usize::MAX),
        (EXPORT_JOB_MAX_BYTES - benoetigt).min(BLOCKSPEICHER_MAX_BYTES),
    ))
}

fn kontrolliere(abbruch: &mut dyn FnMut() -> bool) -> Result<(), SchnittFehler> {
    if abbruch() {
        Err(SchnittFehler::Abgebrochen)
    } else {
        Ok(())
    }
}

/// Behält Originalkoordinaten und Wandler-Ränder; niemals den Clip selbst
/// zerschneiden, denn davon hängen Hüllen und die absolute Automation ab.
/// Die Quellen eines Renderlaufs: je Pfad die vermessene Quelle (Metadaten und Codec-Vorlauf
/// einmal), je Clip eine eigene Kopie mit eigenen warmen Decodern, dazu der [`Blockspeicher`].
struct Quellenlauf {
    je_pfad: HashMap<PathBuf, crate::ressourcen::pcm_stream::PcmQuelle>,
    je_clip: Vec<Option<crate::ressourcen::pcm_stream::PcmQuelle>>,
    speicher: Blockspeicher,
}

impl Quellenlauf {
    /// Je Clip eigene warme Decoder: Teilten sich zwei Clips derselben Datei an verschiedenen
    /// Stellen den Decoderpool der Quellkopie, nähme der eine dem anderen den Decoder weg (bei AAC
    /// gilt jeder Decoder vor dem Ziel als passend) — der andere müsste vom Dateianfang neu
    /// dekodieren. Die Kopie ist billig (`Arc`-Fassung, kein neues Vermessen).
    fn quelle(
        &mut self,
        index: usize,
        c: &Clip,
    ) -> Result<&crate::ressourcen::pcm_stream::PcmQuelle, SchnittFehler> {
        if self.je_clip[index].is_none() {
            let basis = self.je_pfad.get(&c.pfad).ok_or(SchnittFehler::Leer)?;
            let anker = basis.anker().ok_or(SchnittFehler::Leer)?;
            self.je_clip[index] = Some(basis.clone().mit_anker(Arc::clone(anker)));
        }
        self.je_clip[index].as_ref().ok_or(SchnittFehler::Leer)
    }

    /// Ein verklungener Clip gibt seine Decoder frei.
    fn verklungen(&mut self, index: usize) {
        if let Some(q) = self.je_clip.get_mut(index) {
            *q = None;
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn quelle_im_block(
    lauf: &mut Quellenlauf,
    index: usize,
    c: &Clip,
    m: Quellenmass,
    mass: Mass,
    n: usize,
    geometrie: usize,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Option<Exportquelle>, SchnittFehler> {
    let (start, len) = lage_in_samples(c, mass.je_takt, geometrie);
    let von = mass.versatz.max(start);
    let bis = (mass.versatz + n).min(start + len);
    if von >= bis {
        return Ok(None);
    }
    let schritt = f64::from(m.abtastrate) / f64::from(mass.ziel_rate);
    let quellstart = c.quelle_start_s * f64::from(m.abtastrate);
    let rand = crate::audio::dsp::reichweite_fest(schritt) as u64 + 2;
    let anfang = (quellstart + (von - start) as f64 * schritt)
        .floor()
        .max(0.0) as u64;
    let ende = (quellstart + (bis - start) as f64 * schritt)
        .ceil()
        .max(0.0) as u64;
    let anfang = anfang.saturating_sub(rand).min(m.frames);
    let ende = ende.saturating_add(rand).min(m.frames).max(anfang);
    if anfang == ende {
        return Ok(None);
    }
    lauf.quelle(index, c)?;
    let Quellenlauf {
        je_clip, speicher, ..
    } = lauf;
    let quelle = je_clip[index].as_ref().ok_or(SchnittFehler::Leer)?;
    let pcm = speicher
        .ausschnitt(&c.pfad, quelle, anfang, ende, QUELLFENSTER_BYTES, abbruch)
        .map_err(|e| streamfehler(c, e))?;
    Ok(Some(Exportquelle::ausschnitt(
        Arc::new(decode::TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            2,
            m.abtastrate,
            (ende - anfang) as usize,
        )),
        anfang as usize,
        m.frames as usize,
    )))
}

fn streamfehler(c: &Clip, e: crate::ressourcen::pcm_stream::Streamfehler) -> SchnittFehler {
    if matches!(e, crate::ressourcen::pcm_stream::Streamfehler::Abgebrochen) {
        SchnittFehler::Abgebrochen
    } else {
        SchnittFehler::Quelleninfo {
            pfad: c.pfad.clone(),
            grund: e.to_string(),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn rendere_original(
    auftrag: &Auftrag,
    wahl: Wahl,
    fahne: bool,
    basis: &Exportbasis<'_>,
    (max_bytes, speicher_deckel): (usize, u64),
    ordner: &Path,
    abbruch: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(u64),
) -> Result<PcmSpool, SchnittFehler> {
    let Exportbasis::Original { bestand, masse } = basis else {
        return Err(SchnittFehler::Leer);
    };
    let jt = samples_je_takt(auftrag.tempo, auftrag.abtastrate)
        .ok_or(SchnittFehler::Tempo(auftrag.tempo))?;
    let ende = auftrag
        .clips
        .iter()
        .map(|c| (c.start_takt + c.laenge_takte) * jt)
        .fold(0.0f64, f64::max);
    let sekunden = ende / f64::from(auftrag.abtastrate);
    if !sekunden.is_finite() || sekunden > MAX_SEKUNDEN {
        return Err(SchnittFehler::ZuLang { sekunden });
    }
    let geometrie = schlussframe(ende);
    let (versatz, inhalt) = wahl.fenster(geometrie, jt);
    if inhalt == 0 {
        return Err(SchnittFehler::Leer);
    }
    let solo = auftrag.spuren.iter().any(|s| s.solo);
    let hoerbare: Vec<bool> = auftrag
        .clips
        .iter()
        .map(|c| {
            c.gain != 0.0
                && wahl.nur_spur.is_none_or(|s| s == c.spur)
                && auftrag
                    .spuren
                    .get(c.spur)
                    .is_none_or(|s| spur_klingt(s, solo))
        })
        .collect();
    if !hoerbare.iter().any(|b| *b) {
        return Err(SchnittFehler::AllesStumm);
    }
    let mut ketten: Vec<_> = auftrag
        .spuren
        .iter()
        .enumerate()
        .filter(|(i, s)| {
            !s.eingefroren
                && !s.kette.umgangen()
                && auftrag
                    .clips
                    .iter()
                    .enumerate()
                    .any(|(k, c)| hoerbare[k] && c.spur == *i)
        })
        .map(|(i, s)| {
            (
                i,
                crate::schnitt_kette::Spurzug::neu(&s.kette, auftrag.abtastrate as f32),
            )
        })
        .collect();
    let mit_fahne = fahne && wahl.bereich.is_some() && !ketten.is_empty();
    let vor = if ketten.is_empty() {
        0
    } else {
        crate::schnitt_kette::vorlauf_frames(auftrag.abtastrate).min(versatz)
    };
    let mass = Mass {
        je_takt: jt,
        ziel_rate: auftrag.abtastrate,
        huelle: ((HUELLE_MS / 1000.0) * f64::from(auftrag.abtastrate)).round() as usize,
        versatz,
    };
    let kanten = wirksame_fades(&auftrag.clips, &auftrag.spuren, mass, geometrie, &hoerbare);
    let stufen: Vec<_> = auftrag
        .spuren
        .iter()
        .map(|s| {
            let (g, gl, gr) = spurstufe(s);
            Stufe { g, gl, gr }
        })
        .collect();
    let mut gedehnt = crate::schnitt_warp::Dehnspeicher::neu();
    // Metadaten/Codec-Vorlauf einmal je Quelle vorbereiten, nicht je Ausgabeblock.
    let mut quellen = Quellenlauf {
        je_pfad: HashMap::new(),
        je_clip: vec![None; auftrag.clips.len()],
        speicher: Blockspeicher::neu(speicher_deckel),
    };
    for (i, c) in auftrag.clips.iter().enumerate() {
        if !hoerbare[i]
            || quellen.je_pfad.contains_key(&c.pfad)
            || crate::schnitt_warp::dehnung_sauber(c.dehnung) != 1.0
            || c.lokaler_warp.is_some()
        {
            continue;
        }
        kontrolliere(abbruch)?;
        let haltung = bestand.haltung(&c.pfad).ok_or(SchnittFehler::Leer)?;
        let quelle = crate::ressourcen::pcm_stream::PcmQuelle::aus_haltung(haltung, abbruch)
            .map_err(|e| streamfehler(c, e))?
            .mit_anker(Arc::clone(haltung.anker()));
        quellen.je_pfad.insert(c.pfad.clone(), quelle);
    }
    let aus_frames = inhalt
        + if mit_fahne {
            (FAHNE_MAX_S * f64::from(auftrag.abtastrate)).ceil() as usize
        } else {
            0
        };
    let eingangsende = mit_fahne.then_some(versatz + inhalt);
    let anfang = versatz - vor;
    let ende = versatz + aus_frames;
    let mut frame = anfang;
    let mut aus = PcmSpool::neu(ordner).map_err(SchnittFehler::Datei)?;
    let mut summe = vec![0.0f32; BLOCK_FRAMES * 2];
    let mut scratch = summe.clone();
    let master = if wahl.nur_spur.is_some() {
        1.0
    } else {
        db_zu_linear_bounce(auftrag.master_db)
    };
    let schwelle = crate::audio::dsp::db_zu_linear(FAHNE_SCHWELLE_DBFS);
    let mut letzter = inhalt as u64;
    while frame < ende {
        kontrolliere(abbruch)?;
        // Bereichsgrenze ist eine echte Eingangsgrenze, keine DSP-Neuinitialisierung.
        let n = BLOCK_FRAMES.min(ende - frame).min(if frame < versatz {
            versatz - frame
        } else {
            usize::MAX
        });
        let mass = Mass {
            versatz: frame,
            ..mass
        };
        let summe = &mut summe[..n * 2];
        summe.fill(0.0);
        // Ungefilterte Clips zuerst, dann Kettenspuren in Originalreihenfolge.
        // Genau diese Additionsreihenfolge trägt der Ganzpuffer-Renderer.
        for (i, c) in auftrag.clips.iter().enumerate() {
            if !hoerbare[i] || ketten.iter().any(|(s, _)| *s == c.spur) {
                continue;
            }
            let (start, len) = lage_in_samples(c, jt, geometrie);
            if start + len <= frame {
                quellen.verklungen(i);
            }
            if start >= frame + n
                || start + len <= frame
                || eingangsende.is_some_and(|e| frame >= e)
            {
                continue;
            }
            let quelle = if crate::schnitt_warp::dehnung_sauber(c.dehnung) == 1.0
                && c.lokaler_warp.is_none()
            {
                quelle_im_block(
                    &mut quellen,
                    i,
                    c,
                    *masse.get(&c.pfad).ok_or(SchnittFehler::Leer)?,
                    mass,
                    n,
                    geometrie,
                    abbruch,
                )?
            } else {
                Some(quelle_fuer(
                    c,
                    mass,
                    &mut gedehnt,
                    bestand.zugriff(max_bytes),
                    abbruch,
                )?)
            };
            if let Some(quelle) = quelle {
                mische_clip(
                    summe,
                    geometrie,
                    c,
                    &quelle,
                    mass,
                    stufen.get(c.spur).copied().unwrap_or(Stufe::NEUTRAL),
                    auftrag.spuren.get(c.spur).and_then(spurbahn),
                    kanten[i],
                    eingangsende,
                    abbruch,
                )?;
            }
        }
        // Die Kettenausgabe wird unten in einem eigenen Durchlauf addiert.
        // (Siehe rendere_kettenblock; dieselbe Reihenfolge, derselbe Zustand.)
        rendere_kettenblock(
            auftrag,
            basis,
            &mut quellen,
            &hoerbare,
            &stufen,
            &kanten,
            &mut ketten,
            &mut gedehnt,
            mass,
            geometrie,
            eingangsende,
            max_bytes,
            &mut scratch[..n * 2],
            summe,
            abbruch,
        )?;
        if frame >= versatz {
            if master != 1.0 {
                for v in summe.iter_mut() {
                    *v *= master;
                }
            }
            for (i, f) in summe.as_chunks::<2>().0.iter().enumerate() {
                if frame + i >= versatz + inhalt
                    && (f[0].abs() >= schwelle || f[1].abs() >= schwelle)
                {
                    letzter = (frame + i - versatz + 1) as u64;
                }
            }
            aus.schreibe(summe).map_err(SchnittFehler::Datei)?;
            melde(aus.frames().min(inhalt as u64));
        }
        frame += n;
    }
    if mit_fahne {
        aus.kuerze(letzter).map_err(SchnittFehler::Datei)?;
    }
    Ok(aus)
}

#[allow(clippy::too_many_arguments)]
fn rendere_kettenblock(
    a: &Auftrag,
    basis: &Exportbasis<'_>,
    quellen: &mut Quellenlauf,
    hoerbare: &[bool],
    stufen: &[Stufe],
    kanten: &[(Kante, Kante)],
    ketten: &mut [(usize, crate::schnitt_kette::Spurzug)],
    gedehnt: &mut crate::schnitt_warp::Dehnspeicher,
    mass: Mass,
    geometrie: usize,
    eingangsende: Option<usize>,
    max_bytes: usize,
    scratch: &mut [f32],
    summe: &mut [f32],
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<(), SchnittFehler> {
    let Exportbasis::Original { bestand, masse } = basis else {
        return Err(SchnittFehler::Leer);
    };
    for (spur, zug) in ketten {
        kontrolliere(abbruch)?;
        scratch.fill(0.0);
        for (i, c) in a.clips.iter().enumerate() {
            if !hoerbare[i] || c.spur != *spur || eingangsende.is_some_and(|e| mass.versatz >= e) {
                continue;
            }
            let (start, len) = lage_in_samples(c, mass.je_takt, geometrie);
            if start + len <= mass.versatz {
                quellen.verklungen(i);
            }
            if start >= mass.versatz + scratch.len() / 2 || start + len <= mass.versatz {
                continue;
            }
            let quelle = if crate::schnitt_warp::dehnung_sauber(c.dehnung) == 1.0
                && c.lokaler_warp.is_none()
            {
                quelle_im_block(
                    quellen,
                    i,
                    c,
                    *masse.get(&c.pfad).ok_or(SchnittFehler::Leer)?,
                    mass,
                    scratch.len() / 2,
                    geometrie,
                    abbruch,
                )?
            } else {
                Some(quelle_fuer(
                    c,
                    mass,
                    gedehnt,
                    bestand.zugriff(max_bytes),
                    abbruch,
                )?)
            };
            if let Some(quelle) = quelle {
                mische_clip(
                    scratch,
                    geometrie,
                    c,
                    &quelle,
                    mass,
                    stufen.get(c.spur).copied().unwrap_or(Stufe::NEUTRAL),
                    a.spuren.get(c.spur).and_then(spurbahn),
                    kanten[i],
                    eingangsende,
                    abbruch,
                )?;
            }
        }
        for (i, f) in scratch.as_chunks::<2>().0.iter().enumerate() {
            let (l, r) = zug.schritt(f[0], f[1]);
            summe[i * 2] += l;
            summe[i * 2 + 1] += r;
        }
    }
    Ok(())
}

fn rendere_arrangement(
    p: &arrangement::ArrangementPack,
    a: &Auftrag,
    wahl: Wahl,
    w: &Exportwunsch,
    ordner: &Path,
    abbruch: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(u64),
) -> Result<PcmSpool, SchnittFehler> {
    if p.rate != a.abtastrate {
        return Err(SchnittFehler::Tempo(a.tempo));
    }
    let jt = samples_je_takt(a.tempo, p.rate).ok_or(SchnittFehler::Tempo(a.tempo))?;
    let (von, len) = wahl.fenster(p.basis_frames, jt);
    if len == 0 {
        return Err(SchnittFehler::Leer);
    }
    let bis = if w.fahne {
        (von + len)
            .saturating_add(p.rate as usize * 10)
            .min(p.frames)
    } else {
        von + len
    };
    let master = wahl.nur_spur.is_none().then_some(w.mastermix).flatten();
    let anfang = if master.is_some() { 0 } else { von };
    let liste = p.liste(a.tempo).map_err(|_| SchnittFehler::Leer)?;
    let gain = if wahl.nur_spur.is_none() {
        db_zu_linear_bounce(a.master_db)
    } else {
        1.0
    };
    let mut out = PcmSpool::neu(ordner).map_err(SchnittFehler::Datei)?;
    let mut block = vec![0.0f32; BLOCK_FRAMES * 2];
    let mut frame = anfang;
    let mut letzter = (von + len - anfang) as u64;
    let schwelle = crate::audio::dsp::db_zu_linear(FAHNE_SCHWELLE_DBFS);
    while frame < bis {
        kontrolliere(abbruch)?;
        let n = BLOCK_FRAMES.min(bis - frame);
        let block = &mut block[..n * 2];
        block.fill(0.0);
        for c in &liste.clips {
            if wahl.nur_spur.is_some_and(|s| s != c.spur) {
                continue;
            }
            for i in 0..n {
                let (l, r) = p.stems[c.spur].pcm.frame(frame + i);
                block[i * 2] += l * c.gain * c.gl;
                block[i * 2 + 1] += r * c.gain * c.gr;
            }
        }
        if gain != 1.0 {
            for v in block.iter_mut() {
                *v *= gain;
            }
        }
        for (i, f) in block.as_chunks::<2>().0.iter().enumerate() {
            if frame + i >= von + len && (f[0].abs() >= schwelle || f[1].abs() >= schwelle) {
                letzter = (frame + i - anfang + 1) as u64;
            }
        }
        out.schreibe(block).map_err(SchnittFehler::Datei)?;
        frame += n;
        melde((frame.saturating_sub(von)).min(len) as u64);
    }
    if w.fahne && wahl.bereich.is_some() {
        out.kuerze(letzter).map_err(SchnittFehler::Datei)?;
    }
    if let Some(master) = master {
        out = crate::audio::mastermix::rendere_stream(&mut out, p.rate, master, abbruch)?;
        if von > 0 {
            let mut geschnitten = out.daneben().map_err(SchnittFehler::Datei)?;
            let mut frame = von as u64;
            while frame < out.frames() {
                kontrolliere(abbruch)?;
                let n = (out.frames() - frame).min(BLOCK_FRAMES as u64) as usize;
                out.lies(frame, &mut block[..n * 2])
                    .map_err(SchnittFehler::Datei)?;
                geschnitten
                    .schreibe(&block[..n * 2])
                    .map_err(SchnittFehler::Datei)?;
                frame += n as u64;
            }
            out = geschnitten;
        }
    }
    Ok(out)
}

fn quantisiere(pcm: &mut [f32], bits: Bitformat, dither: Dither, wuerfel: &mut Wuerfel) {
    let schritt = bits.schritt();
    if schritt <= 0.0 {
        return;
    }
    for x in pcm {
        let mut wert = *x;
        if dither == Dither::Auto {
            let rauschen = (wuerfel.naechster() + wuerfel.naechster() - 1.0) * schritt;
            let schritte = wert / schritt;
            if schritte != schritte.round() {
                wert += rauschen;
            }
        }
        *x = (wert / schritt).round() * schritt;
    }
}

enum Schreiber {
    Wav(crate::aufnahme::WavSchreiber),
    Flac(Box<crate::flac::FlacSchreiber>),
}
fn flac_fehler(e: crate::flac::FlacFehler) -> SchnittFehler {
    match e {
        crate::flac::FlacFehler::Datei(io) => SchnittFehler::Datei(io),
        andere => SchnittFehler::Datei(std::io::Error::other(andere.to_string())),
    }
}

fn schreibe(
    roh: &mut PcmSpool,
    datei: (&Path, std::fs::File),
    rate: u32,
    w: &Exportwunsch,
    abbruch: &mut dyn FnMut() -> bool,
    melde_frames: &mut dyn FnMut(u64),
) -> Result<(f32, Ausgabestand), SchnittFehler> {
    use crate::audio::truepeak::{TAPS_PRO_PHASE, TruePeak4x};
    let bits = w.bits();
    let (pfad, datei) = datei;
    let mut schreiber = match w.format {
        Format::Wav => {
            // Samt INFO-Chunk, der erst hinterher angehängt wird.
            stream_pcm::pruefe_wav_frames_mit_zusatz(roh.frames(), bits.bits(), info_reserve(w))
                .map_err(SchnittFehler::Datei)?;
            drop(datei);
            let schreiber = crate::aufnahme::WavSchreiber::neu_mit_bits(pfad, rate, 2, bits.bits())
                .map_err(SchnittFehler::Datei)?;
            #[cfg(test)]
            let schreiber = if let Some(g) = SCHREIBGRENZE.with(std::cell::Cell::get) {
                schreiber.mit_grenze(g)
            } else {
                schreiber
            };
            Schreiber::Wav(schreiber)
        }
        Format::Flac => Schreiber::Flac(Box::new(
            crate::flac::FlacSchreiber::aus_datei(datei, 2, rate, roh.frames() * 2)
                .map_err(flac_fehler)?,
        )),
    };
    let mut wuerfel = Wuerfel::neu(w.dither_seed);
    let mut messer = TruePeak4x::default();
    let mut vorher = 0.0f32;
    let mut begrenzte_frames = 0;
    let mut block = vec![0.0; BLOCK_FRAMES * 2];
    let mut frame = 0;
    while frame < roh.frames() {
        kontrolliere(abbruch)?;
        let n = (roh.frames() - frame).min(BLOCK_FRAMES as u64) as usize;
        let block = &mut block[..n * 2];
        roh.lies(frame, block).map_err(SchnittFehler::Datei)?;
        vorher = vorher.max(groesster_betrag(block, abbruch)?);
        if bits.ist_reduktion() {
            quantisiere(block, bits, w.dither, &mut wuerfel);
            begrenzte_frames += begrenze_auf_format(block, bits);
        }
        for f in block.as_chunks::<2>().0 {
            messer.schritt(f[0], f[1]);
        }
        if exportplatz::schreibgrenze().is_some_and(|g| (frame + n as u64) * 8 > g) {
            return Err(SchnittFehler::Datei(std::io::Error::new(
                std::io::ErrorKind::StorageFull,
                "Datentraeger voll (Pruefgrenze)",
            )));
        }
        match &mut schreiber {
            Schreiber::Wav(s) => s.schreibe(block).map_err(SchnittFehler::Datei)?,
            Schreiber::Flac(s) => s.schreibe(block).map_err(flac_fehler)?,
        }
        frame += n as u64;
        melde_frames(n as u64);
    }
    match schreiber {
        Schreiber::Wav(mut s) => s.sichere().map_err(SchnittFehler::Datei)?,
        Schreiber::Flac(s) => (*s).sichere().map_err(flac_fehler)?,
    }
    messer.stille(TAPS_PRO_PHASE);
    let m = messer.auslesen();
    Ok((
        vorher,
        Ausgabestand {
            format: bits,
            spitze_vor_begrenzung: vorher,
            spitze_final: m.sample_peak[0].max(m.sample_peak[1]) as f32,
            true_peak_final: m.true_peak[0].max(m.true_peak[1]) as f32,
            begrenzte_frames,
        },
    ))
}

/// Was hinter den Daten einer WAV noch angehängt wird: der INFO-Chunk.
fn info_reserve(w: &Exportwunsch) -> u64 {
    if w.wav_info && matches!(w.format, Format::Wav) {
        exportinfo::INFO_MAX_BYTES
    } else {
        0
    }
}

/// Der Streamingweg langer Exporte. Der Ordner kommt aus `exportiere_aus_basis` — einmal
/// bestimmt, für beide Wege; die WAV-INFO hängt dort zentral an.
pub(super) fn exportiere(
    auftrag: &Auftrag,
    w: &Exportwunsch,
    basis: &Exportbasis<'_>,
    ordner: &Path,
    abbruch: &mut dyn FnMut() -> bool,
    melde: &mut dyn FnMut(Fortschritt),
    dateien: &mut exportdateien::ExportDateien,
) -> Result<Vec<Exportdatei>, SchnittFehler> {
    let a = Auftrag {
        abtastrate: w.rate(auftrag),
        ..auftrag.clone()
    };
    let grenzen = budget(&a, basis, w)?;
    let wahlen: Vec<_> = std::iter::once(None)
        .chain(stem_liste(&a, w, basis).into_iter().map(Some))
        .collect();
    let jt = samples_je_takt(a.tempo, a.abtastrate).ok_or(SchnittFehler::Tempo(a.tempo))?;
    let geometrie = match basis {
        Exportbasis::Original { .. } => schlussframe(
            a.clips
                .iter()
                .map(|c| (c.start_takt + c.laenge_takte) * jt)
                .fold(0.0f64, f64::max),
        ),
        Exportbasis::Arrangement(p) => p.basis_frames,
    };
    let (_, inhalt) = Wahl {
        bereich: w.bereich,
        nur_spur: None,
    }
    .fenster(geometrie, jt);
    if inhalt == 0 {
        return Err(SchnittFehler::Leer);
    }
    let reserve_frames = inhalt as u64 + u64::from(a.abtastrate) * 20;
    if matches!(w.format, Format::Wav) {
        // Samt INFO-Reserve vor dem Render.
        stream_pcm::pruefe_wav_frames_mit_zusatz(reserve_frames, w.bits().bits(), info_reserve(w))
            .map_err(SchnittFehler::Datei)?;
    }
    let vorlage = w.namensvorlage.unwrap_or(NAMENSVORLAGE);
    let stamm = sicherer_name(&dateiname(vorlage, w.name, None, w.bereich));
    let ziele: Vec<_> = wahlen.iter().map(|s| zielpfad(ordner, w, *s)).collect();
    let cue = ordner.join(format!("{stamm}.cue"));
    let alt_bytes = if dateien.ersetzt() {
        ziele
            .iter()
            .chain(w.cue_sheet.then_some(&cue))
            .filter_map(|p| std::fs::metadata(p).ok())
            .map(|m| m.len())
            .fold(0u64, u64::saturating_add)
    } else {
        0
    };
    // Fertige Paketdateien, zwei gleichzeitige Spools und Altzielsicherungen.
    let spool_frames = match basis {
        Exportbasis::Arrangement(p) => p.frames as u64,
        _ => reserve_frames,
    };
    exportplatz::pruefe(
        ordner,
        reserve_frames
            .saturating_mul(wahlen.len() as u64)
            .saturating_mul(8)
            .saturating_add(
                spool_frames
                    .saturating_add(u64::from(a.abtastrate) * 20)
                    .saturating_mul(16),
            )
            .saturating_add(alt_bytes)
            .saturating_add(
                w.marken
                    .iter()
                    .map(|m| m.name.len() as u64 + 256)
                    .sum::<u64>(),
            )
            .saturating_add(1_048_576),
    )
    .map_err(SchnittFehler::Datei)?;
    // Was zusammen daraufkommt: der Inhalt je Datei. Die Fahne kennt erst der Render;
    // steht eine Datei fest, zählt ihre wirkliche Länge.
    let mut gesamt = (inhalt as u64).saturating_mul(wahlen.len() as u64);
    let mut bisher = 0u64;
    let mut result = Vec::new();
    for (index, spur) in wahlen.iter().copied().enumerate() {
        kontrolliere(abbruch)?;
        let wahl = Wahl {
            bereich: w.bereich,
            nur_spur: spur,
        };
        let mut teil = |frames: u64| {
            melde(Fortschritt {
                anteil: (index as f32 + 0.5 * (frames as f32 / reserve_frames as f32).min(1.0))
                    / wahlen.len() as f32,
                spur,
                frames: bisher,
                frames_gesamt: gesamt,
            })
        };
        let roh = match basis {
            Exportbasis::Original { .. } => rendere_original(
                &a, wahl, w.fahne, basis, grenzen, ordner, abbruch, &mut teil,
            ),
            Exportbasis::Arrangement(p) => {
                rendere_arrangement(p, &a, wahl, w, ordner, abbruch, &mut teil)
            }
        };
        // Eine Spur, die zwischen Zählen und Rendern nichts mehr hergibt, bekommt keine Datei —
        // wie im Ganzweg.
        let mut roh = match roh {
            Ok(roh) => roh,
            Err(SchnittFehler::AllesStumm | SchnittFehler::Leer) if spur.is_some() => {
                gesamt = gesamt.saturating_sub(inhalt as u64);
                continue;
            }
            Err(e) => return Err(e),
        };
        if let (Exportbasis::Original { .. }, None, Some(master)) = (basis, spur, w.mastermix) {
            roh = crate::audio::mastermix::rendere_stream(&mut roh, a.abtastrate, master, abbruch)?;
        }
        gesamt = gesamt
            .saturating_sub(inhalt as u64)
            .saturating_add(roh.frames());
        let pfad = &ziele[index];
        let (temp, datei) = dateien.vorbereiten_mit_datei(pfad)?;
        let mut geschrieben = 0u64;
        let (spitze, stand) = schreibe(
            &mut roh,
            (&temp, datei),
            a.abtastrate,
            w,
            abbruch,
            &mut |n| {
                geschrieben += n;
                melde(Fortschritt {
                    anteil: (index as f32 + 0.5 + 0.5 * geschrieben as f32 / reserve_frames as f32)
                        / wahlen.len() as f32,
                    spur,
                    frames: bisher + geschrieben,
                    frames_gesamt: gesamt,
                });
            },
        )?;
        bisher += geschrieben;
        result.push(Exportdatei {
            endpruefung: None,
            pfad: pfad.clone(),
            spur,
            dauer_s: roh.frames() as f64 / f64::from(a.abtastrate),
            spitze,
            ausgabe: Some(stand),
            render_herkunft: basis.herkunft(&a, spur, pfad)?,
        });
        melde(Fortschritt {
            anteil: (index + 1) as f32 / wahlen.len() as f32,
            spur,
            frames: bisher,
            frames_gesamt: gesamt,
        });
    }
    if w.cue_sheet {
        kontrolliere(abbruch)?;
        let name = ziele[0].file_name().unwrap_or_default().to_string_lossy();
        let text = cue_text(&name, &stamm, w.marken, w.bereich, a.tempo);
        let temp = dateien.vorbereiten(&cue)?;
        std::fs::write(temp, text.as_bytes()).map_err(SchnittFehler::Datei)?;
        result.push(Exportdatei {
            endpruefung: None,
            pfad: cue,
            spur: None,
            dauer_s: 0.0,
            spitze: 0.0,
            ausgabe: None,
            render_herkunft: None,
        });
    }
    melde(Fortschritt {
        anteil: 1.0,
        spur: None,
        frames: bisher,
        frames_gesamt: bisher,
    });
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(ordner: &Path, rate: u32) -> Auftrag {
        let pfad = ordner.join(format!("quelle-{rate}.wav"));
        let pcm: Vec<f32> = (0..rate * 2)
            .flat_map(|i| {
                let v = (f64::from(i) * 0.131).sin() as f32 * 0.31;
                [v, -v * 0.73]
            })
            .collect();
        schreibe_wav(&pfad, &pcm, rate).unwrap();
        let clip = Clip {
            pfad,
            start_takt: 0.0,
            laenge_takte: 0.9,
            quelle_start_s: 0.0123456789,
            gain: 0.7,
            spur: 0,
            einblend_takte: 0.01,
            ausblend_takte: 0.03,
            einblend_kurve: Some(Kurve::SKurve),
            ausblend_kurve: Some(Kurve::EqualPower),
            dehnung: 1.0,
            lokaler_warp: None,
        };
        let bahn = Pegelbahn::neu([
            BahnPunkt {
                takt: 0.0,
                wert: 0.9,
                kurve: crate::projekt::automation::Kurve::Linear,
            },
            BahnPunkt {
                takt: 0.7,
                wert: 0.13,
                kurve: crate::projekt::automation::Kurve::Linear,
            },
        ])
        .unwrap();
        let spuren = vec![
            Spur::default(),
            Spur {
                kette: crate::schnitt_kette::Kette {
                    filter: -0.4,
                    ..Default::default()
                },
                pegelbahn: bahn,
                ..Default::default()
            },
            Spur {
                kette: crate::schnitt_kette::Kette {
                    filter: 0.3,
                    ..Default::default()
                },
                pan: -0.31,
                ..Default::default()
            },
        ];
        let mut clips = vec![clip.clone()];
        for (spur, start, gain) in [
            (0, 0.137, 0.21),
            (1, 0.0, 0.6),
            (1, 0.143, 0.3),
            (2, 0.023, 0.4),
        ] {
            clips.push(Clip {
                spur,
                start_takt: start,
                gain,
                laenge_takte: 0.6,
                ..clip.clone()
            });
        }
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips,
            spuren,
            master_db: -1.37,
        }
    }

    fn wunsch(name: &str) -> Exportwunsch<'_> {
        Exportwunsch {
            wav_info: false,
            ordner_je_export: false,
            familie: false,
            name,
            format: Format::Wav,
            bereich: None,
            stems: false,
            stem_spuren: None,
            cue_sheet: false,
            marken: &[],
            zielrate: None,
            bitformat: Bitformat::Float32,
            dither: Dither::Auto,
            dither_seed: 12345,
            namensvorlage: None,
            fahne: false,
            mastermix: None,
        }
    }

    #[test]
    fn schnitt_stream_bitgleich_mit_ketten_automation_bereich_und_fahne() {
        let ordner = crate::testordner::Testordner::neu("schnitt-vergleich");
        for rate in [44_100, 48_000, 96_000] {
            let a = fixture(ordner.pfad(), rate);
            let basis = Exportbasis::neu(&a, None, &mut || false).unwrap();
            for wahl in [
                Wahl::GANZ,
                Wahl {
                    bereich: Some(Bereich {
                        von_takt: 0.123,
                        bis_takt: 0.467,
                    }),
                    nur_spur: None,
                },
                Wahl {
                    bereich: Some(Bereich {
                        von_takt: 0.211,
                        bis_takt: 0.511,
                    }),
                    nur_spur: Some(1),
                },
            ] {
                let Exportbasis::Original { bestand, .. } = &basis else {
                    panic!()
                };
                let ganz = rendere_teil_mit_fahne(
                    &a,
                    wahl,
                    true,
                    bestand.zugriff(usize::MAX),
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap();
                let mut stream = rendere_original(
                    &a,
                    wahl,
                    true,
                    &basis,
                    (usize::MAX, BLOCKSPEICHER_MAX_BYTES),
                    ordner.pfad(),
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap();
                assert_eq!(stream.frames(), ganz.frames as u64);
                let mut pcm = vec![0.0; ganz.pcm.len()];
                stream.lies(0, &mut pcm).unwrap();
                let abweichung = ganz
                    .pcm
                    .iter()
                    .zip(&pcm)
                    .position(|(x, y)| x.to_bits() != y.to_bits());
                assert_eq!(abweichung, None, "Rate {rate}, Wahl {wahl:?}");
                assert!(
                    pcm.iter().any(|v| v.abs() > 0.01),
                    "Kontrolle: Quelle muss klingen"
                );
            }
        }
    }

    #[test]
    fn format_dither_und_truepeak_bleiben_ueber_bloecke_bitgleich() {
        let ordner = crate::testordner::Testordner::neu("probe-format");
        let pcm: Vec<f32> = (0..19_123)
            .flat_map(|i| {
                let v = (i as f32 * 0.34).sin() * 1.3;
                [v, -v * 0.5]
            })
            .collect();
        for bits in [Bitformat::Float32, Bitformat::Int16, Bitformat::Int24] {
            for dither in [Dither::Aus, Dither::Auto] {
                let mut w = wunsch("format");
                w.bitformat = bits;
                w.dither = dither;
                let (g, stand) = format_nachbereiten(
                    Gemischt {
                        frames: pcm.len() / 2,
                        pcm: pcm.clone(),
                        spitze: 1.3,
                    },
                    &w,
                    bits,
                    &mut || false,
                )
                .unwrap();
                let p = ordner.join("referenz.wav");
                let q = ordner.join("stream.wav");
                schreibe_vorbereitete_datei(
                    (&p, std::fs::File::create(&p).unwrap()),
                    &g.pcm,
                    48_000,
                    Format::Wav,
                    bits,
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap();
                let mut spool = PcmSpool::neu(ordner.pfad()).unwrap();
                for block in pcm.chunks(2 * 997) {
                    spool.schreibe(block).unwrap();
                }
                let (_, gestueckelt) = schreibe(
                    &mut spool,
                    (&q, std::fs::File::create(&q).unwrap()),
                    48_000,
                    &w,
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap();
                assert_eq!(stand, gestueckelt);
                assert_eq!(std::fs::read(&p).unwrap(), std::fs::read(&q).unwrap());
            }
        }
    }

    /// Schwer (rund 200 MB Quelle, Export und Spool): läuft nur auf ausdrücklichen
    /// Aufruf.
    #[test]
    #[ignore = "schwer: ~200 MB; von Hand mit --ignored"]
    fn langer_schnittexport_ueber_192_mib_ist_vollstaendig() {
        use std::io::{Read, Seek, SeekFrom, Write};
        let ordner = crate::testordner::Testordner::neu("probe-lang");
        let mut a = fixture(ordner.pfad(), 48_000);
        let frames = EXPORT_JOB_MAX_BYTES / 8 + 8193;
        let pfad = a.clips[0].pfad.clone();
        let mut datei = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(&pfad)
            .unwrap();
        datei.set_len(44 + frames * 8).unwrap();
        datei.seek(SeekFrom::Start(4)).unwrap();
        datei
            .write_all(&((36 + frames * 8) as u32).to_le_bytes())
            .unwrap();
        datei.seek(SeekFrom::Start(40)).unwrap();
        datei
            .write_all(&((frames * 8) as u32).to_le_bytes())
            .unwrap();
        datei
            .seek(SeekFrom::Start(44 + (frames - 4096) * 8))
            .unwrap();
        for _ in 0..4096 {
            datei.write_all(&0.3f32.to_le_bytes()).unwrap();
            datei.write_all(&(-0.2f32).to_le_bytes()).unwrap();
        }
        drop(datei);
        a.clips.truncate(1);
        a.spuren.clear();
        a.master_db = 0.0;
        a.clips[0].quelle_start_s = 0.0;
        a.clips[0].laenge_takte = frames as f64 / 96_000.0;
        a.clips[0].einblend_takte = 0.0;
        a.clips[0].ausblend_takte = 0.0;
        let ziel = ordner.join("ausgabe");
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let basis = Exportbasis::neu(&a, None, &mut || false).unwrap();
        // Der lange Weg (erforderlich) kennt Exportordner, WAV-INFO und Familie wie der kurze.
        let mut w = wunsch("lang");
        w.wav_info = true;
        w.ordner_je_export = true;
        w.familie = true;
        assert!(erforderlich(&a, &w, &basis));
        let mut zuletzt = 0;
        let mut gesamt_zuletzt = 0;
        let result = exportiere_mit_abbruch_wahl(&a, &w, false, &mut || false, &mut |f| {
            assert!(f.frames >= zuletzt);
            zuletzt = f.frames;
            gesamt_zuletzt = f.frames_gesamt;
        })
        .unwrap();
        let unterordner = ziel.join("lang");
        assert_eq!(result[0].pfad, unterordner.join("lang.wav"), "Unterordner");
        let mut datei = std::fs::File::open(&result[0].pfad).unwrap();
        let laenge = datei.metadata().unwrap().len();
        assert!(laenge > 44 + frames * 8, "INFO hängt an");
        datei.seek(SeekFrom::Start(44 + frames * 8)).unwrap();
        let mut kennung = [0; 4];
        datei.read_exact(&mut kennung).unwrap();
        assert_eq!(&kennung, b"LIST");
        datei
            .seek(SeekFrom::Start(44 + (frames - 1000) * 8))
            .unwrap();
        let mut sample = [0; 4];
        datei.read_exact(&mut sample).unwrap();
        assert!(
            f32::from_le_bytes(sample) > 0.1,
            "Ton hinter dem Einzelbudget"
        );
        assert_eq!(zuletzt, frames);
        // Die Gesamtzahl ist die Zahl der Datei, ohne Sprung um eine nie geschriebene Reserve.
        assert_eq!(gesamt_zuletzt, frames);
        let pruefung = result[0].endpruefung.as_ref().unwrap();
        assert_eq!(pruefung.frames, frames);
        assert_eq!(pruefung.bytes, laenge, "der Hash deckt die Bytes samt INFO");
        assert!(exportfamilie::manifest_pfad(&result[0].pfad).is_file());
        assert_eq!(
            std::fs::read_dir(&ziel).unwrap().count(),
            1,
            "nur der Unterordner"
        );
        assert_eq!(
            std::fs::read_dir(&unterordner).unwrap().count(),
            2,
            "WAV und Manifest, kein temporärer Rest"
        );
    }

    #[test]
    fn exportpaket_mit_flac_quelle_stems_cue_und_master_ist_bitgleich() {
        let ordner = crate::testordner::Testordner::neu("probe-paket");
        let mut a = fixture(ordner.pfad(), 48_000);
        let flac = ordner.join("quelle.flac");
        let pcm: Vec<f32> = (0..96_000)
            .flat_map(|i| {
                let v = (i as f32 * 0.123).sin() * 0.3;
                [v, -v * 0.7]
            })
            .collect();
        let mut encoder =
            crate::flac::FlacSchreiber::neu(&flac, 2, 48_000, pcm.len() as u64).unwrap();
        encoder.schreibe(&pcm).unwrap();
        encoder.sichere().unwrap();
        for c in &mut a.clips {
            c.pfad = flac.clone();
        }
        let master = crate::audio::mastermix::Mastermix::aus_befehlen([
            crate::commands::AudioBefehl::EffektSetzen {
                typ: crate::audio::Effekttyp::Echo,
                send: 0.5,
                zeit_s: 0.125,
                laenge: 0.4,
                daempfung: 0.2,
            },
        ]);
        let marken = [Marke {
            takt: 0.2,
            name: "Anfang".into(),
        }];
        for format in [Format::Wav, Format::Flac] {
            for (rate, komfort) in [
                (44_100, false),
                (96_000, false),
                (44_100, true),
                (96_000, true),
            ] {
                let mut w = wunsch("paket");
                w.wav_info = komfort;
                w.ordner_je_export = komfort;
                w.familie = komfort;
                w.format = format;
                w.bitformat = Bitformat::Int16;
                w.stems = true;
                w.cue_sheet = true;
                w.marken = &marken;
                w.zielrate = Some(rate);
                w.mastermix = Some(&master);
                let original = ordner.join("original");
                let referenz = {
                    let _umleitung = export_ordner_umlenken(original);
                    exportiere_mit_abbruch_wahl(&a, &w, true, &mut || false, &mut |_| {}).unwrap()
                };
                // Beide Wege laufen durch denselben zentralen Ablauf (Ordner, INFO, Endprüfung,
                // Familie); hier wird nur der Renderweg erzwungen.
                let ziel = ordner.join("stream");
                let ergebnis = {
                    let _umleitung = export_ordner_umlenken(ziel);
                    STREAM_ERZWINGEN.with(|s| s.set(true));
                    let r = exportiere_mit_abbruch_wahl(&a, &w, true, &mut || false, &mut |_| {});
                    STREAM_ERZWINGEN.with(|s| s.set(false));
                    r.unwrap()
                };
                assert_eq!(referenz.len(), ergebnis.len());
                for (alt, neu) in referenz.iter().zip(&ergebnis) {
                    if neu.ausgabe.is_some() {
                        // Auch der Streamingweg trägt die Endprüfung vor der Veröffentlichung.
                        assert!(neu.endpruefung.is_some(), "Endprüfung im Streamingweg");
                        assert_eq!(
                            alt.endpruefung.as_ref().map(|p| &p.inhalt),
                            neu.endpruefung.as_ref().map(|p| &p.inhalt),
                            "dieselben veröffentlichten Bytes samt INFO"
                        );
                    }
                    if format == Format::Wav && neu.spur.is_none() && neu.ausgabe.is_some() {
                        assert_eq!(
                            exportfamilie::manifest_pfad(&neu.pfad).is_file(),
                            komfort,
                            "Familie nur auf Wunsch"
                        );
                    }
                    assert_eq!(neu.pfad.parent().unwrap().ends_with("paket"), komfort);
                    assert_eq!(alt.dauer_s, neu.dauer_s);
                    assert_eq!(alt.ausgabe, neu.ausgabe);
                    assert_eq!(
                        std::fs::read(&alt.pfad).unwrap(),
                        std::fs::read(&neu.pfad).unwrap(),
                        "{format:?}, {rate}, {:?}",
                        alt.spur
                    );
                }
            }
        }
    }

    #[test]
    fn abbruch_und_schreibfehler_erhalten_altziele_ohne_temp_rest() {
        let ordner = crate::testordner::Testordner::neu("abbruch");
        let a = fixture(ordner.pfad(), 48_000);
        let ziel = ordner.join("ausgabe");
        std::fs::create_dir_all(&ziel).unwrap();
        let _umleitung = export_ordner_umlenken(ziel.clone());
        let alt = ziel.join("alt.wav");
        std::fs::write(&alt, b"vorherige Nutzerdatei").unwrap();
        let basis = Exportbasis::neu(&a, None, &mut || false).unwrap();
        for schreibfehler in [false, true] {
            let cancel = std::cell::Cell::new(false);
            let mut dateien = exportdateien::ExportDateien::mit_ersatz(true);
            if schreibfehler {
                exportplatz::SCHREIBLIMIT.with(|g| g.set(Some(8)));
            }
            let r = exportiere(
                &a,
                &wunsch("alt"),
                &basis,
                &ziel,
                &mut || cancel.get(),
                &mut |f| {
                    if !schreibfehler && f.frames > 8192 {
                        cancel.set(true);
                    }
                },
                &mut dateien,
            );
            exportplatz::SCHREIBLIMIT.with(|g| g.set(None));
            let e = dateien.bei_fehler(r.unwrap_err());
            if !schreibfehler {
                assert!(matches!(e, SchnittFehler::Abgebrochen));
            }
            assert_eq!(std::fs::read(&alt).unwrap(), b"vorherige Nutzerdatei");
            assert_eq!(std::fs::read_dir(&ziel).unwrap().count(), 1);
        }
    }

    /// Ein Clip über die ganze Quelle, ohne Kette, Hülle oder Pegel.
    fn ein_clip(pfad: &Path, sekunden: f64, quelle_start_s: f64) -> Clip {
        Clip {
            pfad: pfad.to_path_buf(),
            start_takt: 0.0,
            laenge_takte: sekunden / 2.0,
            quelle_start_s,
            gain: 1.0,
            spur: 0,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,
            lokaler_warp: None,
        }
    }

    /// Eine WAV von siebeneinhalb Quellblöcken, fortlaufend exportiert: eine Öffnung, danach warm —
    /// acht Blockdecodes statt rund vier je Block.
    #[test]
    fn fortlaufender_export_dekodiert_jeden_quellblock_einmal() {
        use crate::ressourcen::pcm_stream::{
            PCM_BLOCK_FRAMES, PcmQuelle, decodearbeit, decodearbeit_beobachten,
        };
        let ordner = crate::testordner::Testordner::neu("zaehlung");
        let pfad = ordner.join("zaehlung.wav");
        let frames = 7 * PCM_BLOCK_FRAMES as usize + PCM_BLOCK_FRAMES as usize / 2;
        let pcm: Vec<f32> = (0..frames)
            .flat_map(|i| {
                let v = (i as f32 * 0.021).sin() * 0.4;
                [v, -v]
            })
            .collect();
        schreibe_wav(&pfad, &pcm, 48_000).unwrap();
        let a = Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![ein_clip(&pfad, frames as f64 / 48_000.0, 0.0)],
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let basis = Exportbasis::neu(&a, None, &mut || false).unwrap();
        let Exportbasis::Original { bestand, .. } = &basis else {
            panic!()
        };
        // Auch ein Clip ohne gewählte Blende trägt die bestehende Schutzblende. Die Kontrolle
        // ist deshalb der produktive Ganzweg, nicht unverändertes Quell-PCM.
        let ganz = rendere_teil_mit_fahne(
            &a,
            Wahl::GANZ,
            false,
            bestand.zugriff(usize::MAX),
            &mut || false,
            &mut |_| {},
        )
        .unwrap();
        decodearbeit_beobachten(&pfad);
        let mut stream = rendere_original(
            &a,
            Wahl::GANZ,
            false,
            &basis,
            (usize::MAX, BLOCKSPEICHER_MAX_BYTES),
            ordner.pfad(),
            &mut || false,
            &mut |_| {},
        )
        .unwrap();
        let arbeit = decodearbeit(&pfad);
        assert_eq!(arbeit.oeffnungen, 1, "{arbeit:?}");
        assert_eq!(
            arbeit.oeffnungen + arbeit.warm,
            8,
            "ein Decode je Quellblock: {arbeit:?}"
        );
        // Derselbe Ton wie im Ganzweg, Frame für Frame einschließlich Schutzblende.
        let mut aus = vec![0.0; ganz.pcm.len()];
        stream.lies(0, &mut aus).unwrap();
        assert_eq!(stream.frames(), ganz.frames as u64);
        assert_eq!(
            aus.iter()
                .zip(&ganz.pcm)
                .position(|(x, y)| x.to_bits() != y.to_bits()),
            None,
            "bitgleich mit Ganzweg"
        );
        assert!(aus.iter().any(|x| x.abs() > 0.1), "Kontrolle: wirklich Ton");
        let Exportbasis::Original { bestand, .. } = &basis else {
            panic!()
        };
        let haltung = bestand.haltung(&pfad).unwrap();
        let alt = PcmQuelle::aus_haltung(haltung, &mut || false)
            .unwrap()
            .mit_anker(std::sync::Arc::clone(haltung.anker()));
        decodearbeit_beobachten(&pfad);
        for von in [0u64, BLOCK_FRAMES as u64] {
            alt.ausschnitt_dekodieren(von, BLOCK_FRAMES as u64, QUELLFENSTER_BYTES, &mut || false)
                .unwrap();
        }
        let vorher = decodearbeit(&pfad);
        assert_eq!(
            vorher.oeffnungen + vorher.warm,
            2,
            "Kontrolle: Einzelne Ausschnitte dekodieren denselben Quellblock zweimal: {vorher:?}"
        );
    }

    fn codec_material(name: &str) -> Option<PathBuf> {
        let pfad = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../proben/testdateien")
            .join(name);
        if pfad.is_file() {
            return Some(pfad);
        }
        assert!(
            std::env::var_os("HADES_CODEC_MATERIAL_PFLICHT").as_deref()
                != Some(std::ffi::OsStr::new("1")),
            "Abnahme braucht {}",
            pfad.display()
        );
        eprintln!(
            "übersprungen: Codec-Testmaterial fehlt unter {}",
            pfad.display()
        );
        None
    }

    #[test]
    fn mp3_und_aac_bleiben_bitgleich_und_dekodieren_linear() {
        use crate::ressourcen::pcm_stream::{decodearbeit, decodearbeit_beobachten};
        let ordner = crate::testordner::Testordner::neu("codec");
        for (name, je_paket) in [
            ("codec_60s_320.mp3", 1_152u64),
            ("codec_60s_256.m4a", 1_024),
        ] {
            let Some(material) = codec_material(name) else {
                continue;
            };
            let endung = Path::new(name)
                .extension()
                .unwrap()
                .to_string_lossy()
                .into_owned();
            let pfad = ordner.join(format!("quelle.{endung}"));
            std::fs::copy(&material, &pfad).unwrap();
            for rate in [44_100, 48_000] {
                let mut zweiter = ein_clip(&pfad, 9.0, 30.0);
                zweiter.start_takt = 2.0;
                zweiter.spur = 1;
                zweiter.gain = 0.5;
                let a = Auftrag {
                    tempo: 120.0,
                    abtastrate: rate,
                    clips: vec![ein_clip(&pfad, 20.0, 1.5), zweiter],
                    spuren: vec![Spur::default(), Spur::default()],
                    master_db: -1.0,
                };
                let basis = Exportbasis::neu(&a, None, &mut || false).unwrap();
                let Exportbasis::Original { bestand, .. } = &basis else {
                    panic!()
                };
                let ganz = rendere_teil_mit_fahne(
                    &a,
                    Wahl::GANZ,
                    false,
                    bestand.zugriff(usize::MAX),
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap();
                decodearbeit_beobachten(&pfad);
                let mut stream = rendere_original(
                    &a,
                    Wahl::GANZ,
                    false,
                    &basis,
                    (usize::MAX, BLOCKSPEICHER_MAX_BYTES),
                    ordner.pfad(),
                    &mut || false,
                    &mut |_| {},
                )
                .unwrap();
                let arbeit = decodearbeit(&pfad);
                assert_eq!(stream.frames(), ganz.frames as u64, "{name} {rate}");
                let mut pcm = vec![0.0; ganz.pcm.len()];
                stream.lies(0, &mut pcm).unwrap();
                assert_eq!(
                    ganz.pcm
                        .iter()
                        .zip(&pcm)
                        .position(|(x, y)| x.to_bits() != y.to_bits()),
                    None,
                    "{name} {rate}: Streamingweg bitgleich mit dem Ganzweg"
                );
                assert!(pcm.iter().any(|v| v.abs() > 0.01), "Kontrolle: Ton");
                // Zwei Clips, je ein kalter Einstieg; alles Weitere warm.
                assert!(arbeit.oeffnungen <= 2, "{name} {rate}: {arbeit:?}");
                // Linear: Jeder Clip dekodiert höchstens bis zu seinem Ende, einmal — bei AAC samt
                // dem unvermeidlichen Vorlauf vom Dateianfang (Clip 1 endet bei 21,5 s, Clip 2 bei
                // 39 s).
                let grenze = (215 + 390) * 44_100 / 10 / je_paket + 2 * 64;
                assert!(
                    arbeit.pakete <= grenze,
                    "{name} {rate}: {} Pakete, Grenze {grenze}",
                    arbeit.pakete
                );
            }
        }
    }
}
