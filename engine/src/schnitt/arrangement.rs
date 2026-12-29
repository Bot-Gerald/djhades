//! Ein vorbereiteter Root-Stem pro tatsächlichem Kanal, für Live/Vorschau/Export.
use super::gruppenbus::{Gruppenbus, KanonischeHand, PegelBericht, RootBus};
use crate::audio::mustervorhoeren::{PatternBusRenderer, arbeitsbytes_busfenster};
use crate::decode::{GeteilterTrack, TrackPuffer};
use crate::projekt::navigation::{Instanzschritt, ebene};
use crate::projekt::planung::{InstrumentBusAdresse, PatternPreviewPlan, TempoIndex};
use crate::projekt::{ClipContent, ObjectId, PitchMode, Project, TrackContent};
use crate::ressourcen::pcm_stream::{PCM_BLOCK_ARBEIT_MAX_BYTES, PCM_BLOCK_BYTES_MAX, PcmBlock};
use crate::ressourcen::renderherkunft::{Renderherkunft, Renderkontext, Renderquelle};
use crate::ressourcen::{Quellschluessel, RessourcenLeihe};
use crate::schnitt_spieler::{Abspielclip, Abspielliste, Quellbasis, Quelle};
use std::collections::VecDeque;
use std::path::PathBuf;

const BLOCK: usize = 2048;
const CACHE_BLOCKS: usize = 16;
pub(super) const MAX_ABSCHNITTE: usize = crate::projekt::MAX_CLIPS * 4;

#[derive(Debug)]
pub(crate) struct RootStem {
    pub bus: RootBus,
    pub pcm: TrackPuffer,
    pub render_herkunft: Option<Renderherkunft>,
}
#[derive(Debug)]
pub(crate) struct ArrangementPack {
    pub stems: Vec<RootStem>,
    pub frames: usize,
    pub basis_frames: usize,
    pub rate: u32,
    pub tempo: crate::projekt::TempoMap,
    pub pegelbericht: PegelBericht,
    pub renderkontext: Option<Renderkontext>,
}

/// Satz einer Root-Spur, deren Kette schon im Stem steckt: Live darübergelegt wirkte sie doppelt.
const KETTE_IM_STEM: &str = "Isolator und Filter dieser Spur stecken schon im vorgerechneten Stem; sie wirken nach dem Loslassen";
/// Satz einer Root-Spur mit klingenden Effekten.
const KETTE_VOR_EFFEKTEN: &str =
    "Isolator und Filter dieser Spur liegen vor ihren Effekten; sie wirken nach dem Loslassen";

/// Warum Isolator und Filter einer Root-Spur nicht live über ihren Stem gelegt werden, sonst `None`.
///
/// Die Live-Kette rechnet der Renderer hinter dem fertigen Stem, also hinter Effekten und Fader; der Plan nach dem
/// Loslassen rechnet dieselbe Kette vor den Effekten in den Stem (Trim → EQ → Filter → FX → Fader,
/// `audio/arrangementkanal.rs`). Ohne klingenden Effekt ist das dasselbe: Fader und Panorama sind Faktoren und
/// vertauschen mit der Kette.
fn kette_live_gesperrt(c: &crate::projekt::ChannelSettings) -> Option<&'static str> {
    let neutral = c.eq == [0.5; 3]
        && c.filter.position == 0.0
        && c.filter.kind == crate::projekt::FilterKind::Sweep;
    if !neutral {
        return Some(KETTE_IM_STEM);
    }
    c.effects
        .iter()
        .any(|e| crate::audio::arrangementkanal::effekt_aktiv(c, e, || true))
        .then_some(KETTE_VOR_EFFEKTEN)
}

impl ArrangementPack {
    pub(crate) fn bytes(&self) -> u64 {
        self.stems
            .iter()
            .map(|s| {
                s.pcm.bytes() as u64 + s.render_herkunft.as_ref().map_or(0, Renderherkunft::bytes)
            })
            .sum::<u64>()
            + self.pegelbericht.bytes()
            + self.renderkontext.as_ref().map_or(0, |k| {
                std::mem::size_of::<Renderkontext>() as u64
                    + k.projekt.len() as u64
                    + k.revision.len() as u64
            })
    }
    /// Keine Kanal-DSP im Schnittrenderer: Der Pack trägt sie schon.
    pub(crate) fn liste(&self, tempo: f64) -> Result<Abspielliste, String> {
        let solo = self
            .stems
            .iter()
            .any(|s| s.bus.enabled && s.bus.channel.solo);
        let clips = self
            .stems
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                if !s.bus.enabled || s.bus.channel.mute || (solo && !s.bus.channel.solo) {
                    return None;
                }
                let (gain, pan) = if s.bus.vor_fader && !s.bus.eingefroren {
                    (
                        super::db_zu_linear_bounce(s.bus.channel.gain_db as f32),
                        s.bus.channel.pan as f32,
                    )
                } else {
                    (1.0, 0.0)
                };
                // Dieselbe Funktion wie Altweg und Kanal, samt Klemmung.
                let (gl, gr) = super::pan_gains(pan);
                Some(Abspielclip {
                    pfad: PathBuf::from(format!("hades-intern-arrangement-{}", s.bus.track.0)),
                    start: 0,
                    laenge: self.frames,
                    quelle_start_s: 0.0,
                    spur: i,
                    gain,
                    gl,
                    gr,
                    ein: super::Kante {
                        art: super::Kurve::Linear,
                        n: 0,
                    },
                    aus: super::Kante {
                        art: super::Kurve::Linear,
                        n: 0,
                    },
                    dehnung: 1.0,
                    lokaler_warp: None,
                })
            })
            .collect();
        Ok(Abspielliste {
            frames: self.frames,
            je_takt: super::samples_je_takt(tempo, self.rate)
                .ok_or("Arrangementtempo ist ungültig")?,
            abtastrate: self.rate,
            clips,
            ketten: Vec::new(),
            bahnen: Vec::new(),
        })
    }
    pub(crate) fn plan(
        lease: &RessourcenLeihe<Self>,
        tempo: f64,
    ) -> Result<crate::schnitt_renderer::Plan, String> {
        let liste = lease.liste(tempo)?;
        let quellen = liste
            .clips
            .iter()
            .map(|c| {
                Quelle::binde_basis(
                    c,
                    Quellbasis::Arrangement {
                        pack: lease.clone(),
                        spur: c.spur,
                    },
                    lease.rate,
                )
            })
            .collect();
        Ok(crate::schnitt_renderer::Plan::mit_tafel(
            liste,
            quellen,
            Self::live_tafel(lease),
        ))
    }
    /// Die Live-Tafel des Pack-Plans: je Root-Stem ein Platz, Index wie `Abspielclip::spur`.
    ///
    /// Der Fader steckt entweder im Abspielclip (Root-Spur vor dem Fader) oder im Stem; in beiden Fällen ist er die
    /// Basis, und der Live-Wert wirkt als Verhältnis dazu. Isolator und Filter sind in den Stem gerechnet: Live
    /// darübergelegt werden sie nur, wo dort die neutrale Kette steht und kein Effekt klingt ([`kette_live_gesperrt`]).
    fn live_tafel(lease: &RessourcenLeihe<Self>) -> crate::schnitt_live::LiveTafel {
        let basis = lease
            .stems
            .iter()
            .map(|s| {
                let c = &s.bus.channel;
                crate::schnitt_live::SpurBasis {
                    spur: s.bus.spur.map(usize::from),
                    gain: super::db_zu_linear_bounce(c.gain_db as f32),
                    pan: c.pan as f32,
                    kette: crate::schnitt_kette::Kette::default(),
                    // Eine eingefrorene Spur weist schon `gesperrt` ab.
                    kette_gesperrt: kette_live_gesperrt(c),
                    hat_bahn: s.bus.spur.is_some_and(|n| lease.pegelbericht.hat_spur(n)),
                    gesperrt: s.bus.eingefroren.then_some(
                        "Die Spur ist eingefroren: ihr Stem trägt Pegel, Panorama und Kette",
                    ),
                }
            })
            .collect();
        crate::schnitt_live::LiveTafel::neu(basis, Some(lease.clone()))
    }
    pub(crate) fn klingende_spuren(&self) -> Vec<usize> {
        let solo = self
            .stems
            .iter()
            .any(|s| s.bus.enabled && s.bus.channel.solo);
        self.stems
            .iter()
            .enumerate()
            .filter_map(|(i, s)| {
                (s.bus.enabled
                    && !s.bus.channel.mute
                    && (!solo || s.bus.channel.solo)
                    && (!s.bus.vor_fader
                        || s.bus.eingefroren
                        || super::db_zu_linear_bounce(s.bus.channel.gain_db as f32) > 0.0))
                    .then_some(i)
            })
            .collect()
    }
    fn fenster(
        &self,
        auftrag: &super::Auftrag,
        wahl: super::Wahl,
        fahne: bool,
    ) -> Result<(usize, usize), super::SchnittFehler> {
        let jt = super::samples_je_takt(auftrag.tempo, self.rate)
            .ok_or(super::SchnittFehler::Tempo(auftrag.tempo))?;
        let (von, len) = wahl.fenster(self.basis_frames, jt);
        if len == 0 {
            return Err(super::SchnittFehler::Leer);
        }
        let bis = if fahne {
            von.saturating_add(len)
                .saturating_add(self.rate as usize * 10)
                .min(self.frames)
        } else {
            von + len
        };
        Ok((von, bis))
    }
    pub(super) fn herkunft_arbeit(&self, stems: bool) -> u64 {
        let mut mix = std::collections::HashSet::new();
        let mut bytes = 4096u64;
        for i in self.klingende_spuren() {
            if let Some(h) = &self.stems[i].render_herkunft {
                mix.extend(h.quellen.iter());
                if stems {
                    bytes = bytes.saturating_add(h.bytes() + 4096);
                }
            }
        }
        bytes.saturating_add(mix.iter().map(|q| q.bytes() * 2).sum::<u64>())
    }
    pub(super) fn exportbudget(
        &self,
        auftrag: &super::Auftrag,
        wahl: super::Wahl,
        wunsch: &super::Exportwunsch,
    ) -> Result<super::Exportbudget, super::SchnittFehler> {
        if self.rate != auftrag.abtastrate {
            return Err(super::SchnittFehler::Tempo(auftrag.tempo));
        }
        let (von, bis) = self.fenster(auftrag, wahl, wunsch.fahne)?;
        let master = wunsch.mastermix.is_some() && wahl.nur_spur.is_none();
        let input = if master { bis } else { bis - von };
        let reserve = super::EXPORT_FESTE_RESERVE_BYTES
            + if master {
                super::MASTERMIX_MIXER_BYTES + (u64::from(self.rate) * 11 * 8) * 3
            } else {
                0
            };
        let peak = reserve
            .saturating_add(input as u64 * 8 * if master { 3 } else { 1 })
            .saturating_add(self.herkunft_arbeit(wunsch.stems));
        if peak > super::EXPORT_JOB_MAX_BYTES {
            return Err(super::SchnittFehler::Speicherbudget {
                benoetigt: peak,
                erlaubt: super::EXPORT_JOB_MAX_BYTES,
            });
        }
        if self.klingende_spuren().is_empty() {
            return Err(super::SchnittFehler::AllesStumm);
        }
        Ok(super::Exportbudget {
            quelle_max_bytes: 0,
            frames: bis - von,
            arbeits_frames: input,
        })
    }
    /// Master bekommt die gesamte tatsächliche Vorgeschichte bis zur Bereichsgrenze.
    /// Erst das fertige Master-PCM wird am vorderen Bereichsrand abgeschnitten.
    pub(crate) fn gemischt(
        &self,
        auftrag: &super::Auftrag,
        wahl: super::Wahl,
        wunsch: &super::Exportwunsch,
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<super::Gemischt, super::SchnittFehler> {
        let _ = self.exportbudget(auftrag, wahl, wunsch)?;
        let (von, bis) = self.fenster(auftrag, wahl, wunsch.fahne)?;
        let master = if wahl.nur_spur.is_none() {
            wunsch.mastermix
        } else {
            None
        };
        let anfang = if master.is_some() { 0 } else { von };
        let liste = self
            .liste(auftrag.tempo)
            .map_err(|_| super::SchnittFehler::Leer)?;
        let mut pcm = vec![0.0f32; (bis - anfang) * 2];
        for c in &liste.clips {
            if wahl.nur_spur.is_some_and(|s| s != c.spur) {
                continue;
            }
            let stem = &self.stems[c.spur];
            for n in anfang..bis {
                if n % 4096 == 0 && abbruch() {
                    return Err(super::SchnittFehler::Abgebrochen);
                }
                let (l, r) = stem.pcm.frame(n);
                let i = (n - anfang) * 2;
                pcm[i] += l * c.gain * c.gl;
                pcm[i + 1] += r * c.gain * c.gr;
            }
        }
        let g = if wahl.nur_spur.is_none() {
            super::db_zu_linear_bounce(auftrag.master_db)
        } else {
            1.0
        };
        if g != 1.0 {
            for (i, v) in pcm.iter_mut().enumerate() {
                if i % 8192 == 0 && abbruch() {
                    return Err(super::SchnittFehler::Abgebrochen);
                }
                *v *= g;
            }
        }
        if wunsch.fahne && wahl.bereich.is_some() {
            // Der vorbereitete Eingang endet an der Bereichsgrenze. Nur dessen Null-Ausklang
            // wird nach der vorhandenen -60-dB-Regel getrimmt.
            let jt = super::samples_je_takt(auftrag.tempo, self.rate)
                .ok_or(super::SchnittFehler::Tempo(auftrag.tempo))?;
            let (start, len) = wahl.fenster(self.basis_frames, jt);
            let inhalt = start + len - anfang;
            let behalten = super::fahne_laenge(&pcm[inhalt * 2..], self.rate);
            pcm.truncate((inhalt + behalten) * 2);
        }
        if let Some(master) = master {
            pcm = crate::audio::mastermix::rendere(&pcm, self.rate, master, abbruch)
                .map_err(|_| super::SchnittFehler::Abgebrochen)?;
            if von > 0 {
                pcm.drain(..von * 2);
            }
        }
        let frames = pcm.len() / 2;
        let spitze = super::groesster_betrag(&pcm, abbruch)?;
        Ok(super::Gemischt {
            pcm,
            frames,
            spitze,
        })
    }
}
#[derive(Debug, Clone)]
pub(crate) struct AudioAbschnitt {
    pub adresse: InstrumentBusAdresse,
    pub clip: Abspielclip,
    pub source_ids: Vec<String>,
    start_original: i64,
    laenge_original: usize,
    ein: super::Kante,
    aus: super::Kante,
}
impl AudioAbschnitt {
    /// Die Hülle, mit der der Bounce diesen Abschnitt mischt.
    pub(crate) fn huelle(&self) -> (i64, usize, super::Kante, super::Kante) {
        (
            self.start_original,
            self.laenge_original,
            self.ein,
            self.aus,
        )
    }

    /// Nur ein unbeschnittener Rootclip kann seine Originalhülle unmittelbar tragen.
    pub(crate) fn flacher_live_clip(&self) -> Option<Abspielclip> {
        if !self.adresse.pfad.is_empty()
            || i64::try_from(self.clip.start).ok()? != self.start_original
            || self.clip.laenge != self.laenge_original
        {
            return None;
        }
        let mut clip = self.clip.clone();
        clip.ein = self.ein;
        clip.aus = self.aus;
        Some(clip)
    }
}
#[derive(Debug)]
pub(crate) struct AudioBereit {
    pub abschnitt: AudioAbschnitt,
    pub quelle: Quelle,
    pub render_herkunft: Option<Renderherkunft>,
}
impl AudioBereit {
    pub(crate) fn binde(abschnitt: AudioAbschnitt, basis: Quellbasis, rate: u32) -> Self {
        let mut quelle = Quelle::binde_basis(&abschnitt.clip, basis, rate);
        // Sichtbare Fenster beginnen später, ohne Cursor oder Fade neu zu starten.
        quelle.quelle_start +=
            (abschnitt.clip.start as i64 - abschnitt.start_original) as f64 * quelle.schritt;
        Self {
            abschnitt,
            quelle,
            render_herkunft: None,
        }
    }
}
fn kurve(wert: &str) -> Option<super::Kurve> {
    match wert {
        "equalPower" => Some(super::Kurve::EqualPower),
        "sKurve" => Some(super::Kurve::SKurve),
        "linear" => Some(super::Kurve::Linear),
        _ => None,
    }
}
/// Musikalische Bereichsgrenze einmal in die absolute Projektuhr uebertragen.
/// Nur Offline-Ausgabe begrenzen; originale Clips und Effektvorgeschichte bleiben erhalten.
pub(crate) fn begrenze_eingang(
    p: &Project,
    plan: &mut PatternPreviewPlan,
    bereich: Option<super::Bereich>,
) -> Result<(), String> {
    let Some(b) = bereich else {
        return Ok(());
    };
    let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(p.tempo.0[0].bpm, Some(&p.tempo))?;
    let bereich = super::Bereich {
        von_takt: uhr.referenztakt(b.von_takt)?,
        bis_takt: uhr.referenztakt(b.bis_takt)?,
    };
    let frames = usize::try_from(plan.frames).map_err(|_| "Arrangement ist zu lang")?;
    let jt = super::samples_je_takt(uhr.tempo(), plan.sample_rate)
        .ok_or("Arrangementtempo ist ungueltig")?;
    let (von, len) = super::Wahl {
        bereich: Some(bereich),
        nur_spur: None,
    }
    .fenster(frames, jt);
    if len == 0 {
        return Err(super::SchnittFehler::Leer.to_string());
    }
    plan.frames = (von + len) as u64;
    Ok(())
}

pub(crate) fn audio_abschnitte(p: &Project, rate: u32) -> Result<Vec<AudioAbschnitt>, String> {
    p.validate()?;
    let mut out = Vec::new();
    let mut gesehen = 0;
    entfalte_audio(p, rate, &[], &mut gesehen, &mut out)?;
    Ok(out)
}
fn entfalte_audio(
    p: &Project,
    rate: u32,
    pfad: &[Instanzschritt],
    gesehen: &mut usize,
    out: &mut Vec<AudioAbschnitt>,
) -> Result<(), String> {
    let sicht = ebene(p, pfad)?;
    let Some(fenster) = &sicht.globales_fenster else {
        return Ok(());
    };
    let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(p.tempo.0[0].bpm, Some(&p.tempo))?;
    let index = TempoIndex::new(&p.tempo, rate).map_err(|e| e.to_string())?;
    let tempo = uhr.tempo();
    let je_takt = super::samples_je_takt(tempo, rate).ok_or("Arrangementtempo ist ungültig")?;
    let mut stuecke = Vec::new();
    let mut quellzuordnung = Vec::new();
    let mut exakte_lagen = Vec::new();
    let mut boeden = Vec::new();
    for view in &sicht.clips {
        let c = &view.clip;
        let ClipContent::Audio {
            source_id,
            source_start,
            source_duration: _,
            warp,
        } = &c.content
        else {
            continue;
        };
        if c.muted || c.is_frozen_original() {
            continue;
        }
        let track = sicht
            .spuren
            .iter()
            .position(|t| t.id == c.track_id)
            .ok_or("Audiospur fehlt")?;
        if !sicht.spuren[track].enabled {
            continue;
        }
        if warp.enabled && !warp.preserve_pitch {
            return Err("Kanonischer Audio-Warp ohne Tonhoehenerhalt ist noch nicht als gemeinsamer Kanalweg verfuegbar".into());
        }
        let source = p
            .sources
            .iter()
            .find(|s| &s.id == source_id)
            .ok_or("Audioquelle fehlt")?;
        let dehnung = if warp.enabled { warp.ratio } else { 1.0 };
        let start = view.global_start.quarters() / 4.0;
        let ende = view.global_ende.quarters() / 4.0;
        let context = if warp.enabled {
            if let Some(c) = &warp.context {
                Some(c.clone())
            } else if !warp.markers.is_empty() {
                Some(crate::schnitt_warp::WarpKontext {
                    phase_takt: Some(0.0),
                    punkte: warp
                        .markers
                        .iter()
                        .map(|m| crate::schnitt_warp::WarpPunkt {
                            quelle_s: m.source.0,
                            takt: m.position.quarters() / 4.0,
                        })
                        .collect(),
                })
            } else {
                None
            }
        } else {
            None
        };
        let map = context
            .as_ref()
            .map(|k| {
                uhr.lokaler_warp(k, start, source_start.0, dehnung)
                    .map(std::sync::Arc::new)
            })
            .transpose()?;
        let gain = 10.0f32.powf(c.gain_db as f32 / 20.0);
        stuecke.push(super::Stueck {
            clip: super::Clip {
                pfad: PathBuf::from(&source.location),
                start_takt: uhr.referenztakt(start)?,
                laenge_takte: uhr.referenzspanne(start, ende - start)?,
                quelle_start_s: crate::projekt::pegel::quellstart_mit_versatz(
                    source_start.0,
                    c.offset_ms,
                ),
                gain: crate::projekt::pegel::wirksamer_pegel(gain, c.polarity),
                spur: track,
                einblend_takte: uhr.referenzspanne(start, c.fades.fade_in.quarters() / 4.0)?,
                ausblend_takte: uhr.referenzspanne(
                    ende - c.fades.fade_out.quarters() / 4.0,
                    c.fades.fade_out.quarters() / 4.0,
                )?,
                einblend_kurve: kurve(&c.fades.in_curve),
                ausblend_kurve: kurve(&c.fades.out_curve),
                dehnung,
                lokaler_warp: map,
            },
            beschreibung: Some(super::Beschreibung {
                quelle_start_s: source_start.0,
                gain,
                dehnung,
                polaritaet: c.polarity,
                versatz_ms: c.offset_ms,
                tonhoehe_halbtoene: c.pitch_semitones,
                tonhoehe_modus: match c.pitch_mode {
                    PitchMode::Speed => super::TonhoeheModus::Geschwindigkeit,
                    PitchMode::PreserveDuration => super::TonhoeheModus::Dauer,
                },
            }),
        });
        quellzuordnung.push((
            source_id.0.clone(),
            PathBuf::from(&source.location),
            track,
            (uhr.referenztakt(start)? * je_takt).round() as i64,
            (uhr.referenztakt(ende)? * je_takt).round() as i64,
        ));
        exakte_lagen.push((view.global_start, view.global_ende));
        boeden.push((
            c.track_id.clone(),
            uhr.referenztakt(start)?,
            c.fades.minimum_ms,
        ));
    }
    let mut clips = super::naht::lege_kanonische_ketten_zusammen(stuecke, tempo, &exakte_lagen)?;
    let original: Vec<_> = clips
        .iter()
        .map(|c| {
            let von = (c.start_takt * je_takt).round() as i64;
            let bis = ((c.start_takt + c.laenge_takte) * je_takt).round() as i64;
            (von, usize::try_from(bis - von).unwrap_or(0))
        })
        .collect();
    let shift = original
        .iter()
        .map(|(v, _)| *v)
        .min()
        .unwrap_or(0)
        .min(0)
        .unsigned_abs() as usize;
    let frames = original
        .iter()
        .map(|(v, l)| (*v + shift as i64) as usize + *l)
        .max()
        .unwrap_or(0);
    for (c, (start, len)) in clips.iter_mut().zip(&original) {
        c.start_takt = (*start + shift as i64) as f64 / je_takt;
        c.laenge_takte = *len as f64 / je_takt;
    }
    let spuren = sicht
        .spuren
        .iter()
        .map(|t| super::Spur {
            eingefroren: super::ist_eingefroren(p, &t.id),
            ..Default::default()
        })
        .collect::<Vec<_>>();
    let boeden = clips
        .iter()
        .zip(&original)
        .map(|(c, (start, _))| {
            let id = &sicht.spuren[c.spur].id;
            let min = boeden
                .iter()
                .find(|(track, t, _)| track == id && ((*t * je_takt).round() as i64) == *start)
                .map_or(super::HUELLE_MS, |(_, _, ms)| *ms);
            (min * f64::from(rate) / 1000.0).round() as usize
        })
        .collect::<Vec<_>>();
    let kanten = super::wirksame_fades_mit_boden(
        &clips,
        &spuren,
        super::Mass {
            je_takt,
            ziel_rate: rate,
            huelle: 0,
            versatz: 0,
        },
        frames,
        &vec![true; clips.len()],
        Some(&boeden),
    );
    let floor = index
        .frame_im_kontext(fenster.start)
        .map_err(|e| e.to_string())?
        .max(0);
    let ceiling = index
        .frame_im_kontext(fenster.ende)
        .map_err(|e| e.to_string())?;
    for ((c, (start, len)), (ein, aus)) in clips.into_iter().zip(original).zip(kanten) {
        let von = start.max(floor);
        let bis = (start + len as i64).min(ceiling);
        if bis <= von {
            continue;
        }
        if out.len() >= MAX_ABSCHNITTE {
            return Err("Mehr als 32768 tatsächliche Audioabschnitte; Teilbereich wählen".into());
        }
        let mut source_ids = Vec::new();
        for (id, path, track, qvon, qbis) in &quellzuordnung {
            if path == &c.pfad
                && *track == c.spur
                && *qvon < bis
                && *qbis > von
                && !source_ids.contains(id)
            {
                source_ids.push(id.clone());
            }
        }
        if source_ids.is_empty() {
            return Err("Audioabschnitt ohne urspruengliche Source-ID".into());
        }
        out.push(AudioAbschnitt {
            source_ids,
            adresse: InstrumentBusAdresse {
                track: sicht.spuren[c.spur].id.clone(),
                pfad: pfad.to_vec(),
            },
            clip: Abspielclip {
                pfad: c.pfad,
                start: von as usize,
                laenge: (bis - von) as usize,
                quelle_start_s: c.quelle_start_s,
                spur: 0,
                gain: c.gain,
                gl: 1.0,
                gr: 1.0,
                ein: super::Kante {
                    art: super::Kurve::Linear,
                    n: 0,
                },
                aus: super::Kante {
                    art: super::Kurve::Linear,
                    n: 0,
                },
                dehnung: c.dehnung,
                lokaler_warp: c.lokaler_warp,
            },
            start_original: start,
            laenge_original: len,
            ein,
            aus,
        });
    }
    // Auch ein vollständig beschnittener Teil kostet nur seine Metadaten.
    for view in &sicht.clips {
        let ClipContent::Arrangement { repeats, .. } = &view.clip.content else {
            continue;
        };
        if view.clip.muted || view.clip.is_frozen_original() || view.globales_fenster.is_none() {
            continue;
        }
        for r in 0..*repeats {
            *gesehen += 1;
            if *gesehen > MAX_ABSCHNITTE {
                return Err("Mehr als 32768 tatsächliche Gruppeninstanzen".into());
            }
            let mut next = pfad.to_vec();
            next.push(Instanzschritt {
                clip: view.clip.id.clone(),
                wiederholung: r,
            });
            entfalte_audio(p, rate, &next, gesehen, out)?;
        }
    }
    Ok(())
}
/// Vor der ersten DSP-/PCM-Allokation prüfen. Der Decoder und sein begrenzter
/// Blockvorrat sind im selben Job, kein verschachtelter Brokerjob.
/// Reine Pruefung des Arrangement-FX-Budgets, ohne DSP- oder PCM-Allokation.
pub(crate) fn aktive_effekte_pruefen(p: &Project) -> Result<(), String> {
    super::gruppenbus::effekt_budget_vorab(p, &[])?;
    let mut pfade = VecDeque::from([Vec::new()]);
    let mut busse = 0u64;
    while let Some(pfad) = pfade.pop_front() {
        let sicht = ebene(p, &pfad)?;
        if sicht.globales_fenster.is_none() {
            continue;
        }
        for t in &sicht.spuren {
            if !matches!(
                t.content,
                TrackContent::Audio | TrackContent::Instrument { .. }
            ) {
                continue;
            }
            busse += 1;
        }
        if busse > 256 {
            return Err("Arrangement ueberschreitet 256 Kanaele".into());
        }
        for c in &sicht.clips {
            if let ClipContent::Arrangement { repeats, .. } = &c.clip.content
                && !c.clip.muted
                && !c.clip.is_frozen_original()
                && c.globales_fenster.is_some()
            {
                for r in 0..*repeats {
                    if pfade.len() >= MAX_ABSCHNITTE {
                        return Err("Zu viele tatsaechliche Gruppeninstanzen".into());
                    }
                    let mut next = pfad.clone();
                    next.push(Instanzschritt {
                        clip: c.clip.id.clone(),
                        wiederholung: r,
                    });
                    pfade.push_back(next);
                }
            }
        }
        if pfade.len() > MAX_ABSCHNITTE {
            return Err("Zu viele tatsaechliche Gruppeninstanzen".into());
        }
    }
    Ok(())
}

#[cfg(test)]
mod aktive_effekte_pruefen_tests {
    use super::*;

    #[test]
    fn wiederholungen_begrenzt_queues_vor_dem_einfuegen() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let gruppe = p
            .clips
            .iter_mut()
            .find(|clip| clip.id.0 == "aussen")
            .unwrap();
        let ClipContent::Arrangement { repeats, .. } = &mut gruppe.content else {
            panic!("Testclip muss eine Arrangementgruppe sein");
        };
        *repeats = u32::MAX;

        assert!(
            aktive_effekte_pruefen(&p)
                .unwrap_err()
                .contains("Zu viele tatsaechliche Gruppeninstanzen")
        );
    }
}

pub(crate) fn arbeitsbedarf(
    p: &Project,
    plan: &PatternPreviewPlan,
    mit_fahne: bool,
) -> Result<(u64, u64), String> {
    if !(8000..=192000).contains(&plan.sample_rate) {
        return Err("Arrangementrate muss zwischen 8 und 192 kHz liegen".into());
    }
    let effects = super::gruppenbus::effekt_budget_vorab(p, &plan.arrangement_automation)? as u64;
    let mut pfade = VecDeque::from([Vec::new()]);
    let mut roots = 0u64;
    let mut busse = 0u64;
    while let Some(pfad) = pfade.pop_front() {
        let sicht = ebene(p, &pfad)?;
        if sicht.globales_fenster.is_none() {
            continue;
        }
        for t in &sicht.spuren {
            if !matches!(
                t.content,
                TrackContent::Audio | TrackContent::Instrument { .. }
            ) {
                continue;
            }
            busse += 1;
            if pfad.is_empty() {
                roots += 1;
            }
        }
        if busse > 256 {
            return Err("Arrangement ueberschreitet 256 Kanaele".into());
        }
        for c in &sicht.clips {
            if let ClipContent::Arrangement { repeats, .. } = &c.clip.content
                && !c.clip.muted
                && !c.clip.is_frozen_original()
                && c.globales_fenster.is_some()
            {
                for r in 0..*repeats {
                    let mut next = pfad.clone();
                    next.push(Instanzschritt {
                        clip: c.clip.id.clone(),
                        wiederholung: r,
                    });
                    pfade.push_back(next);
                }
            }
        }
        if pfade.len() > MAX_ABSCHNITTE {
            return Err("Zu viele tatsächliche Gruppeninstanzen".into());
        }
    }
    let frames = plan
        .frames
        .checked_add(if mit_fahne {
            u64::from(plan.sample_rate) * 10
        } else {
            0
        })
        .ok_or("Arrangementdauer ist zu groß")?;
    let result = frames
        .checked_mul(8)
        .and_then(|n| n.checked_mul(roots))
        .and_then(|n| n.checked_add(PegelBericht::reserve(p, plan)))
        .ok_or("Root-Stems sind zu groß")?;
    let raw = arbeitsbytes_busfenster(plan)?;
    // Echo hält zwei Sekunden Stereo; diese Grenze deckt auch die kleineren
    // Freeverb-Kamm-/Allpassringe inklusive ihrer Verwaltungsdaten ab.
    let fx = effects * ((u64::from(plan.sample_rate) * 2 + 4) * 8 + 65536);
    let graph = raw
        .checked_add(result)
        .and_then(|n| {
            n.checked_add(PCM_BLOCK_ARBEIT_MAX_BYTES + CACHE_BLOCKS as u64 * PCM_BLOCK_BYTES_MAX)
        })
        .and_then(|n| n.checked_add(busse * BLOCK as u64 * 8 + fx + 32 * 1024 * 1024))
        .ok_or("Arrangement-Arbeitsbedarf ist zu groß")?;
    let peak = graph;
    if peak > super::EXPORT_JOB_MAX_BYTES {
        return Err(format!(
            "Arrangement braucht {:.0} MiB bei einem Limit von 192 MiB; kürzeren Teilbereich vorrechnen",
            peak as f64 / 1048576.0
        ));
    }
    Ok((peak, result))
}
struct CacheBlock {
    key: Quellschluessel,
    von: u64,
    pcm: PcmBlock,
}
/// Konservative Ergebnis-/Arbeitsreserve vor der Brokeranmeldung; kein Callback.
pub(crate) fn herkunft_reserve(
    p: &Project,
    plan: &PatternPreviewPlan,
    audio: &[AudioBereit],
    samples: &[(ObjectId, Renderquelle)],
) -> Result<u64, String> {
    let root = |a: &InstrumentBusAdresse| -> Result<ObjectId, String> {
        match a.pfad.first() {
            None => Ok(a.track.clone()),
            Some(s) => p
                .clips
                .iter()
                .find(|c| c.id == s.clip)
                .map(|c| c.track_id.clone())
                .ok_or_else(|| "Rootinstanz der Herkunft fehlt".into()),
        }
    };
    let mut quellen =
        std::collections::HashMap::<ObjectId, std::collections::HashSet<&Renderquelle>>::new();
    for a in audio {
        if a.abschnitt.clip.start as u64 >= plan.frames {
            continue;
        }
        if let Some(h) = &a.render_herkunft {
            quellen
                .entry(root(&a.abschnitt.adresse)?)
                .or_default()
                .extend(h.quellen.iter());
        }
    }
    for adresse in &plan.bus_adressen {
        if let Some((_, q)) = samples.iter().find(|(track, _)| track == &adresse.track) {
            quellen.entry(root(adresse)?).or_default().insert(q);
        }
    }
    let roots = p
        .arrangements
        .iter()
        .find(|a| a.id == p.root_arrangement_id)
        .ok_or("Root fehlt")?
        .track_ids
        .len();
    // Konservative Vecwachstumsreserve nur fuer die tatsaechlich zugeordneten Rootkennungen.
    Ok(roots as u64 * 4096
        + quellen
            .values()
            .flat_map(|q| q.iter())
            .map(|q| q.bytes() * 2)
            .sum::<u64>())
}
#[cfg(test)]
pub(crate) fn rendere(
    p: Project,
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    audio: Vec<AudioBereit>,
    haende: &[KanonischeHand],
    mit_fahne: bool,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<ArrangementPack, String> {
    rendere_mit_herkunft(
        p,
        plan,
        samples,
        audio,
        haende,
        mit_fahne,
        &[],
        false,
        abbruch,
    )
}
#[allow(clippy::too_many_arguments)]
pub(crate) fn rendere_mit_herkunft(
    p: Project,
    plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    audio: Vec<AudioBereit>,
    haende: &[KanonischeHand],
    mit_fahne: bool,
    sample_herkunft: &[(ObjectId, Renderquelle)],
    herkunft_vollstaendig: bool,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<ArrangementPack, String> {
    let (_, result_max) = arbeitsbedarf(&p, &plan, mit_fahne)?;
    let result_max = result_max.saturating_add(if herkunft_vollstaendig {
        herkunft_reserve(&p, &plan, &audio, sample_herkunft)?
    } else {
        0
    });
    let rate = plan.sample_rate;
    let frames = usize::try_from(plan.frames).map_err(|_| "Arrangement ist zu lang")?;
    let automation = plan.arrangement_automation.clone();
    let mut pattern = PatternBusRenderer::neu(plan, samples, abbruch)?;
    let mut graph = Gruppenbus::neu(&p, rate, automation, haende)?;
    let pattern_map = pattern
        .adressen
        .iter()
        .map(|a| graph.index(a))
        .collect::<Result<Vec<_>, _>>()?;
    let audio_map = audio
        .iter()
        .map(|a| graph.index(&a.abschnitt.adresse))
        .collect::<Result<Vec<_>, _>>()?;
    let mut herkunft = vec![Renderherkunft::default(); graph.roots.len()];
    if herkunft_vollstaendig {
        for (a, &bus) in audio.iter().zip(&audio_map) {
            if a.abschnitt.clip.start >= frames || a.abschnitt.clip.laenge == 0 {
                continue;
            }
            if let Some(root) = graph.herkunft_root(bus) {
                let h = a
                    .render_herkunft
                    .as_ref()
                    .ok_or("Audio-Eingangsherkunft fehlt")?;
                herkunft[root].erweitern(h)?;
            }
        }
        for (adresse, &bus) in pattern.adressen.iter().zip(&pattern_map) {
            let sample_erwartet = p.tracks.iter().any(|t| t.id == adresse.track
                && matches!(&t.content, TrackContent::Instrument { instrument } if instrument.sample_source_id.is_some()));
            if sample_erwartet
                && !sample_herkunft
                    .iter()
                    .any(|(track, _)| track == &adresse.track)
            {
                return Err("Sample-Eingangsherkunft fehlt".into());
            }
            if let Some(root) = graph.herkunft_root(bus)
                && let Some((_, q)) = sample_herkunft
                    .iter()
                    .find(|(track, _)| track == &adresse.track)
            {
                herkunft[root].aufnehmen(q.clone())?;
            }
        }
    }
    let maximum = frames
        .checked_add(if mit_fahne { rate as usize * 10 } else { 0 })
        .ok_or("Fahne ist zu lang")?;
    let mut outputs = graph
        .roots
        .iter()
        .map(|_| Vec::with_capacity(maximum * 2))
        .collect::<Vec<_>>();
    let mut in_frame = vec![(0.0, 0.0); graph.anzahl()];
    let mut out_frame = vec![(0.0, 0.0); graph.roots.len()];
    let mut busfenster = vec![vec![0.0f32; BLOCK * 2]; graph.anzahl()];
    let mut scratch = vec![0.0f32; BLOCK * 2];
    let mut cache = VecDeque::<CacheBlock>::with_capacity(CACHE_BLOCKS);
    let mut benoetigt = Vec::with_capacity(4);
    let mut fertig = 0;
    while fertig < maximum {
        if abbruch() {
            return Err("Arrangement abgebrochen".into());
        }
        // An der Inhaltsgrenze den Restblock wirklich beenden. Ein ruhender Graph braucht
        // danach keine Fahne; volles Block würde stumme Frames an bereits fertig
        // gerenderte Stems anhängen.
        let len = BLOCK.min(if fertig < frames {
            frames - fertig
        } else {
            maximum - fertig
        });
        let pattern_len = len.min(frames.saturating_sub(fertig));
        if pattern_len > 0 {
            pattern.rendere_fenster(pattern_len, abbruch)?;
        }
        for bus in &mut busfenster {
            bus[..len * 2].fill(0.0);
        }
        if fertig < frames {
            for (a, &bus) in audio.iter().zip(&audio_map) {
                let c = &a.abschnitt.clip;
                let q = &a.quelle;
                if c.start >= fertig + len || c.start + c.laenge <= fertig {
                    continue;
                }
                q.benoetigte_bloecke(c, fertig, len, &mut benoetigt);
                if benoetigt.len() > CACHE_BLOCKS {
                    return Err("Audiofenster überschreitet den festen Blockvorrat".into());
                }
                if let Some(pcm) = q.pcm_quelle() {
                    for &von in &benoetigt {
                        if let Some(i) = cache
                            .iter()
                            .position(|b| &b.key == pcm.schluessel() && b.von == von)
                        {
                            let alt = cache.remove(i).expect("geprüfter Cacheindex");
                            cache.push_back(alt);
                            continue;
                        }
                        if cache.len() == CACHE_BLOCKS {
                            cache.pop_front();
                        }
                        let block = pcm
                            .block_im_renderworker(von, abbruch)
                            .map_err(|e| e.to_string())?;
                        cache.push_back(CacheBlock {
                            key: pcm.schluessel().clone(),
                            von,
                            pcm: block,
                        });
                    }
                }
                scratch[..len * 2].fill(0.0);
                let mut fehlt = false;
                crate::schnitt_spieler::mische_fenster_mit_leser(
                    c,
                    q,
                    fertig,
                    &mut scratch[..len * 2],
                    None,
                    1.0,
                    |i| {
                        if i < 0 || i as u64 >= q.basis.frames().unwrap_or(u64::MAX) {
                            return Some((0.0, 0.0));
                        }
                        let v = if let Some(pcm) = q.pcm_quelle() {
                            cache
                                .iter()
                                .filter(|b| &b.key == pcm.schluessel())
                                .find_map(|b| b.pcm.frame(i as u64))
                        } else {
                            q.fenster_frame(i, q.basis.frames().unwrap_or(u64::MAX), &[])
                        };
                        if v.is_none() {
                            fehlt = true;
                        }
                        v
                    },
                );
                if fehlt {
                    return Err("Gehaltenes Audiofenster ist unvollständig; keine verfälschte Stille übernehmen".into());
                }
                for i in 0..len {
                    let at = (fertig + i) as i64 - a.abschnitt.start_original;
                    let env = if at >= 0 && (at as usize) < a.abschnitt.laenge_original {
                        super::huellwert(
                            at as usize,
                            a.abschnitt.laenge_original,
                            a.abschnitt.ein,
                            a.abschnitt.aus,
                        )
                    } else {
                        0.0
                    };
                    busfenster[bus][i * 2] += scratch[i * 2] * env;
                    busfenster[bus][i * 2 + 1] += scratch[i * 2 + 1] * env;
                }
            }
        }
        for i in 0..len {
            let frame = fertig + i;
            for (v, b) in in_frame.iter_mut().zip(&busfenster) {
                *v = (b[i * 2], b[i * 2 + 1]);
            }
            if i < pattern_len {
                for (b, &bus) in pattern.busse().iter().zip(&pattern_map) {
                    in_frame[bus].0 += b[i * 2];
                    in_frame[bus].1 += b[i * 2 + 1];
                }
            }
            graph.schritt(frame as u64, &in_frame, &mut out_frame)?;
            if out_frame
                .iter()
                .any(|(l, r)| !l.is_finite() || !r.is_finite())
            {
                return Err("Arrangement erzeugt nichtendliches PCM; Auftrag verworfen".into());
            }
            for (pcm, (l, r)) in outputs.iter_mut().zip(&out_frame) {
                pcm.push(*l);
                pcm.push(*r);
            }
        }
        // Einmal je Block: Denormals aus allen Kanälen des Graphen räumen, wie im Live-Callback.
        graph.saeubere();
        fertig += len;
        if fertig >= frames && (!mit_fahne || graph.ruht()) {
            break;
        }
    }
    let pegelbericht = graph.pegelbericht();
    let stems = graph
        .roots
        .into_iter()
        .zip(outputs)
        .zip(herkunft)
        .map(|((bus, pcm), h)| RootStem {
            render_herkunft: herkunft_vollstaendig.then_some(h),
            bus,
            pcm: TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, fertig),
        })
        .collect();
    let pack = ArrangementPack {
        stems,
        frames: fertig,
        basis_frames: frames,
        rate,
        tempo: p.tempo,
        pegelbericht,
        renderkontext: None,
    };
    if pack.bytes() > result_max {
        return Err("Root-Stems überschreiten ihre vorherige Reservierung".into());
    }
    Ok(pack)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
    use crate::ressourcen::pcm_stream::PcmQuelle;
    use crate::ressourcen::quellanker::Quellenhaltung;
    use crate::ressourcen::{Bedarf, Grenzen, Jobklasse, Ressourcenart, Ressourcenschluessel};
    use std::io::Write;
    struct Datei {
        ordner: PathBuf,
        pfad: PathBuf,
    }
    impl Drop for Datei {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.ordner);
        }
    }
    fn wav() -> Datei {
        let ordner = std::env::temp_dir().join(format!(
            "hades-arrangement-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&ordner).unwrap();
        let pfad = ordner.join("quelle.wav");
        let mut f = std::fs::File::create(&pfad).unwrap();
        let frames = 48000u32;
        f.write_all(b"RIFF").unwrap();
        f.write_all(&(36 + frames * 4).to_le_bytes()).unwrap();
        f.write_all(b"WAVEfmt ").unwrap();
        f.write_all(&16u32.to_le_bytes()).unwrap();
        f.write_all(&1u16.to_le_bytes()).unwrap();
        f.write_all(&2u16.to_le_bytes()).unwrap();
        f.write_all(&48000u32.to_le_bytes()).unwrap();
        f.write_all(&192000u32.to_le_bytes()).unwrap();
        f.write_all(&4u16.to_le_bytes()).unwrap();
        f.write_all(&16u16.to_le_bytes()).unwrap();
        f.write_all(b"data").unwrap();
        f.write_all(&(frames * 4).to_le_bytes()).unwrap();
        for n in 0..frames {
            let l = ((n as f32 * 0.073).sin() * 4000.0) as i16;
            let r = -l;
            f.write_all(&l.to_le_bytes()).unwrap();
            f.write_all(&r.to_le_bytes()).unwrap();
        }
        Datei { ordner, pfad }
    }
    fn projekt(datei: &Datei) -> Project {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.automation.clear();
        for pat in &mut p.patterns {
            pat.automation_ids.clear();
        }
        for t in &mut p.tracks {
            t.channel = crate::projekt::ChannelSettings::default();
            if let TrackContent::Instrument { instrument } = &mut t.content {
                instrument.name = "sub".into();
            }
        }
        for c in &mut p.clips {
            c.fades.minimum_ms = 0.0;
        }
        p.sources[0].location = datei.pfad.to_string_lossy().into_owned();
        p
    }
    fn audio(p: &Project) -> Vec<AudioBereit> {
        audio_abschnitte(p, 48000)
            .unwrap()
            .into_iter()
            .map(|a| {
                let h = Quellenhaltung::nehmen(&a.clip.pfad, &mut || false).unwrap();
                let quelle = PcmQuelle::aus_haltung(&h, &mut || false)
                    .unwrap()
                    .mit_anker(std::sync::Arc::clone(h.anker()));
                AudioBereit::binde(a, Quellbasis::Blockweise(quelle), 48000)
            })
            .collect()
    }
    #[test]
    fn renderherkunft_folgt_dem_echten_rootgraph_und_aendert_kein_pcm() {
        let datei_a = wav();
        let datei_b = wav();
        let mut p = projekt(&datei_a);
        let mut zweite = p.sources[0].clone();
        zweite.id = ObjectId("andere-quelle".into());
        zweite.location = datei_b.pfad.to_string_lossy().into_owned();
        p.sources.push(zweite.clone());
        let mut track = p
            .tracks
            .iter()
            .find(|t| matches!(&t.content, TrackContent::Audio))
            .unwrap()
            .clone();
        track.id = ObjectId("andere-rootspur".into());
        track.channel = crate::projekt::ChannelSettings::default();
        p.arrangements
            .iter_mut()
            .find(|a| a.id == p.root_arrangement_id)
            .unwrap()
            .track_ids
            .push(track.id.clone());
        let mut c = p
            .clips
            .iter()
            .find(|c| matches!(&c.content, ClipContent::Audio { .. }))
            .unwrap()
            .clone();
        c.id = ObjectId("anderer-clip".into());
        c.track_id = track.id.clone();
        c.arrangement_id = p.root_arrangement_id.clone();
        c.processing.clear();
        c.start = crate::projekt::MusicalTime::ZERO;
        if let ClipContent::Audio {
            source_id, warp, ..
        } = &mut c.content
        {
            *source_id = zweite.id.clone();
            *warp = crate::projekt::Warp::default();
        }
        p.tracks.push(track.clone());
        p.clips.push(c);
        p.validate().unwrap();
        let mut aud = audio(&p);
        for a in &mut aud {
            let fassung = a.quelle.pcm_quelle().unwrap().fassung();
            let mut h = Renderherkunft::default();
            for id in &a.abschnitt.source_ids {
                h.aufnehmen(Renderquelle::aus(Some(id.clone()), fassung))
                    .unwrap();
            }
            a.render_herkunft = Some(h);
        }
        let plan = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let pack = rendere_mit_herkunft(
            p.clone(),
            plan,
            &[],
            aud,
            &[],
            false,
            &[],
            true,
            &mut || false,
        )
        .unwrap();
        let other = pack.stems.iter().find(|s| s.bus.track == track.id).unwrap();
        assert_eq!(
            other
                .render_herkunft
                .as_ref()
                .unwrap()
                .quellen
                .iter()
                .map(|q| q.source_id.as_deref())
                .collect::<Vec<_>>(),
            vec![Some(zweite.id.0.as_str())]
        );
        for s in pack.stems.iter().filter(|s| s.bus.track != track.id) {
            assert!(
                !s.render_herkunft
                    .as_ref()
                    .unwrap()
                    .quellen
                    .iter()
                    .any(|q| q.source_id.as_deref() == Some(&zweite.id.0))
            );
        }
        let original = rendere(
            p.clone(),
            crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap(),
            &[],
            audio(&p),
            &[],
            false,
            &mut || false,
        )
        .unwrap();
        assert_eq!(pack.frames, original.frames);
        for (a, b) in pack.stems.iter().zip(&original.stems) {
            for n in 0..pack.frames {
                assert_eq!(a.pcm.frame(n), b.pcm.frame(n));
            }
        }
        assert!(pack.bytes() > original.bytes());
    }

    fn wunsch<'a>(
        master: Option<&'a crate::audio::mastermix::Mastermix>,
        bereich: Option<super::super::Bereich>,
    ) -> super::super::Exportwunsch<'a> {
        super::super::Exportwunsch {
            wav_info: false,
            ordner_je_export: false,
            familie: false,
            name: "Testprojekt",
            format: super::super::Format::Wav,
            bereich,
            stems: true,
            stem_spuren: None,
            cue_sheet: false,
            marken: &[],
            zielrate: None,
            bitformat: super::super::Bitformat::Float32,
            dither: super::super::Dither::Aus,
            dither_seed: 0,
            namensvorlage: None,
            fahne: false,
            mastermix: master,
        }
    }
    #[test]
    fn bereichsfahne_begrenzt_die_echte_tempokarte_einmal() {
        let datei = wav();
        let mut p = projekt(&datei);
        p.tempo = crate::projekt::TempoMap::constant(120.0);
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: crate::projekt::MusicalTime::ticks(960),
            bpm: 60.0,
        });
        for rate in [44100, 48000, 96000] {
            let mut plan =
                crate::projekt::planung::compile_arrangement_pattern_plan(&p, rate).unwrap();
            let vorher = plan.frames;
            begrenze_eingang(&p, &mut plan, None).unwrap();
            assert_eq!(plan.frames, vorher, "Live bekommt keine Auswahl");
            begrenze_eingang(
                &p,
                &mut plan,
                Some(super::super::Bereich {
                    von_takt: 0.25,
                    bis_takt: 0.5,
                }),
            )
            .unwrap();
            assert_eq!(
                plan.frames,
                u64::from(rate) * 3 / 2,
                "Bis Takt 0,5 sind es mit dem Temposprung 1,5 s"
            );
            let begrenzt = plan.frames;
            for b in [
                super::super::Bereich {
                    von_takt: 0.5,
                    bis_takt: 0.25,
                },
                super::super::Bereich {
                    von_takt: 0.0,
                    bis_takt: f64::NAN,
                },
                super::super::Bereich {
                    von_takt: f64::INFINITY,
                    bis_takt: 1.0,
                },
            ] {
                assert!(begrenze_eingang(&p, &mut plan, Some(b)).is_err());
                assert_eq!(
                    plan.frames, begrenzt,
                    "Eine ungueltige Auswahl aendert den Plan nicht"
                );
            }
        }
    }

    #[test]
    fn bereichsfahne_schliesst_spaeteres_audio_und_pattern_aus_und_erhaelt_echo() {
        let datei = wav();
        let mut p = projekt(&datei);
        p.tempo = crate::projekt::TempoMap::constant(120.0);
        let root = p.root_arrangement_id.clone();
        // Root-Instrument bleibt in allen Varianten vorhanden; nur der neue Clip variiert.
        p.arrangements[0]
            .track_ids
            .push(ObjectId("instrument".into()));
        let mut direkte = p
            .clips
            .iter()
            .find(|c| matches!(c.content, ClipContent::Audio { .. }))
            .unwrap()
            .clone();
        direkte.id = ObjectId("fahne-direkt".into());
        direkte.arrangement_id = root.clone();
        direkte.track_id = ObjectId("aussen-spur".into());
        direkte.start = crate::projekt::MusicalTime::ZERO;
        direkte.duration = crate::projekt::MusicalTime::ticks(1920);
        direkte.processing.clear();
        if let ClipContent::Audio { warp, .. } = &mut direkte.content {
            for (i, marker) in warp.markers.iter_mut().enumerate() {
                marker.id = ObjectId(format!("fahne-direkt-marker-{i}"));
            }
        }
        p.clips.push(direkte.clone());
        let kanal = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id.0 == "aussen-spur")
            .unwrap()
            .channel;
        kanal.eq = [0.65, 0.35, 0.6];
        kanal.effects.push(crate::projekt::Effect {
            id: ObjectId("fahne-echo".into()),
            kind: crate::projekt::EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.8,
            beats: 0.125,
            length: 0.6,
            damping: 0.3,
            parameters: crate::projekt::Parameters::new(),
        });
        p.validate().unwrap();
        let b = super::super::Bereich {
            von_takt: 0.125,
            bis_takt: 0.25,
        };
        let render = |p: &Project, b, fahne| {
            let mut plan =
                crate::projekt::planung::compile_arrangement_pattern_plan(p, 48000).unwrap();
            begrenze_eingang(p, &mut plan, b).unwrap();
            rendere(p.clone(), plan, &[], audio(p), &[], fahne, &mut || false).unwrap()
        };
        let pack = render(&p, Some(b), true);
        assert_eq!(pack.basis_frames, 24000);
        assert!(pack.frames > pack.basis_frames);
        assert!(
            (pack.basis_frames..pack.frames).any(|n| pack.stems[0].pcm.frame(n).0.abs() > 0.001),
            "Die Kontrolle braucht echten Echo-Ausklang nach der Grenze"
        );
        let auftrag = super::super::Auftrag {
            tempo: 120.0,
            abtastrate: 48000,
            master_db: -2.0,
            clips: Vec::new(),
            spuren: Vec::new(),
        };
        let master = crate::audio::mastermix::Mastermix::aus_befehlen([
            crate::commands::AudioBefehl::MasterFilter(
                crate::audio::dsp::Filterart::Sweep,
                -0.4,
                0.7,
            ),
        ]);
        let mut spaeter_audio = p.clone();
        direkte.id = ObjectId("fahne-spaeter-audio".into());
        direkte.start = crate::projekt::MusicalTime::ticks(1920);
        if let ClipContent::Audio { warp, .. } = &mut direkte.content {
            for (i, marker) in warp.markers.iter_mut().enumerate() {
                marker.id = ObjectId(format!("fahne-spaeter-marker-{i}"));
            }
        }
        spaeter_audio.clips.push(direkte);
        let mut spaeter_pattern = p.clone();
        let mut pattern = p
            .clips
            .iter()
            .find(|c| matches!(c.content, ClipContent::Pattern { .. }))
            .unwrap()
            .clone();
        pattern.id = ObjectId("fahne-spaeter-pattern".into());
        pattern.arrangement_id = root;
        pattern.start = crate::projekt::MusicalTime::ticks(1920);
        pattern.processing.clear();
        spaeter_pattern.clips.push(pattern);
        let voll = render(&p, None, false);
        for (name, variante) in [("Audio", spaeter_audio), ("Pattern", spaeter_pattern)] {
            variante.validate().unwrap();
            let teil = render(&variante, Some(b), true);
            assert_eq!(pack.basis_frames, teil.basis_frames);
            assert_eq!(pack.frames, teil.frames, "{name}");
            for (a, z) in pack.stems.iter().zip(&teil.stems) {
                for n in 0..pack.frames {
                    assert_eq!(
                        a.pcm.frame(n),
                        z.pcm.frame(n),
                        "Unveraenderter Stem trotz spaeterem {name}, Frame {n}"
                    );
                }
            }
            let ganz = render(&variante, None, false);
            assert!(
                (48000..voll.frames.min(ganz.frames)).any(|n| {
                    voll.stems.iter().zip(&ganz.stems).any(|(a, z)| {
                        let (al, ar) = a.pcm.frame(n);
                        let (zl, zr) = z.pcm.frame(n);
                        (al - zl).abs().max((ar - zr).abs()) > 0.00001
                    })
                }),
                "{name} muss im wirklichen Gegenrender aktiv sein"
            );
            for master in [None, Some(&master)] {
                let mut export = wunsch(master, Some(b));
                export.fahne = true;
                for spur in [None, Some(0)] {
                    let wahl = super::super::Wahl {
                        bereich: Some(b),
                        nur_spur: spur,
                    };
                    let erwartet = pack
                        .gemischt(&auftrag, wahl, &export, &mut || false)
                        .unwrap();
                    let geliefert = teil
                        .gemischt(&auftrag, wahl, &export, &mut || false)
                        .unwrap();
                    assert_eq!(
                        erwartet.pcm,
                        geliefert.pcm,
                        "{name}, Master={}, Stem={spur:?}",
                        master.is_some()
                    );
                    if spur.is_none() {
                        let preview = super::super::rendere_arrangement_vorhoeren(
                            &teil,
                            &auftrag,
                            Some(b),
                            true,
                            master,
                            &mut || false,
                        )
                        .unwrap();
                        assert_eq!(
                            geliefert.pcm, preview.pcm,
                            "Dateivorhoeren liest dieselbe Fahne und Mastervorgeschichte"
                        );
                    }
                }
            }
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn gehaltenes_audio_und_klingen_in_live_vorschau_export_gleich_bei_einer_cpu() {
        vergleich_drei_wege(false).await;
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kanonische_hand_klingt_wirksam_in_live_vorschau_export_und_bericht() {
        vergleich_drei_wege(true).await;
    }
    async fn vergleich_drei_wege(mit_hand: bool) {
        let datei = wav();
        let mut p = projekt(&datei);
        p.tracks
            .iter_mut()
            .find(|t| t.id.0 == "aussen-spur")
            .unwrap()
            .channel
            .eq = [0.7, 0.35, 0.6];
        let haende = if mit_hand {
            let track = p
                .tracks
                .iter()
                .find(|t| t.id.0 == "aussen-spur")
                .unwrap()
                .id
                .clone();
            p.automation.push(crate::projekt::AutomationLane {
                id: ObjectId("pcm-hand-fahrt".into()),
                target_id: track.clone(),
                effect_id: None,
                rhythmus: None,
                parameter: "spurPegel".into(),
                enabled: true,
                mode: crate::projekt::AutomationMode::Read,
                points: vec![crate::projekt::AutomationPoint {
                    id: ObjectId("pcm-hand-punkt".into()),
                    at: crate::projekt::MusicalTime::ZERO,
                    value: 0.2,
                    curve: "linear".into(),
                }],
            });
            vec![KanonischeHand {
                track,
                hand: super::super::PegelHand::neu(0.6, 0.125, Some(0.75)).unwrap(),
            }]
        } else {
            Vec::new()
        };
        let plan = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let (peak, result) = arbeitsbedarf(&p, &plan, false).unwrap();
        let aud = audio(&p);
        let kontrolle = if mit_hand {
            Some(
                rendere(
                    p.clone(),
                    crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap(),
                    &[],
                    audio(&p),
                    &[],
                    false,
                    &mut || false,
                )
                .unwrap(),
            )
        } else {
            None
        };
        let mut grenzen = Grenzen::speicherschonend();
        grenzen.cpu_einheiten = 1;
        grenzen.io_einheiten = 1;
        grenzen.reserve_cpu_live = 0;
        grenzen.reserve_io_live = 0;
        let broker = Laufzeitbroker::neu(grenzen).unwrap();
        let anfrage = broker.anfordern(
            Bedarf {
                klasse: Jobklasse::HoerbaresVorladen,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: peak,
                bytes_ergebnis_max: result,
                ergebnis: Some(Ressourcenschluessel {
                    quelle: Quellschluessel {
                        algorithmus: "proof".into(),
                        fingerprint: "eins".into(),
                        decoder_revision: 1,
                    },
                    art: Ressourcenart::Arrangement,
                    verfahrens_revision: 1,
                    parameter_digest: 0,
                }),
                absicht: None,
            },
            move |_| {
                let pack = rendere(p, plan, &[], aud, &haende, false, &mut || false)?;
                let bytes = pack.bytes();
                Ok::<_, String>(Erzeugt::neu(pack, bytes))
            },
        );
        let pack = tokio::time::timeout(std::time::Duration::from_secs(20), anfrage)
            .await
            .expect("kein verschachtelter Job darf die einzige CPU blockieren")
            .unwrap();
        let live = ArrangementPack::plan(&pack, 120.0).unwrap();
        let mut pcm = vec![0.0; pack.frames * 2];
        let mut ketten = crate::schnitt_kette::Ketten::neu(&live.liste.ketten, 48000, 0);
        crate::schnitt_spieler::rendere_fenster(
            &live.liste,
            &live.quellen,
            0,
            &mut pcm,
            &mut ketten,
        );
        let auftrag = super::super::Auftrag {
            tempo: 120.0,
            abtastrate: 48000,
            clips: Vec::new(),
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let export = pack
            .gemischt(
                &auftrag,
                super::super::Wahl {
                    bereich: None,
                    nur_spur: None,
                },
                &wunsch(None, None),
                &mut || false,
            )
            .unwrap();
        let preview = super::super::rendere_arrangement_vorhoeren(
            &pack,
            &auftrag,
            None,
            false,
            None,
            &mut || false,
        )
        .unwrap();
        assert!(pcm.iter().any(|v| v.abs() > 0.01));
        assert_eq!(pcm, export.pcm);
        assert_eq!(pcm, preview.pcm);
        if let Some(kontrolle) = kontrolle {
            let bus = &pack.stems[0].pcm;
            let ohne = &kontrolle.stems[0].pcm;
            for n in 0..12000 {
                assert_eq!(bus.frame(n), ohne.frame(n), "Vor dem Handbeginn {n}");
            }
            assert!(
                (13000..72000.min(pack.basis_frames))
                    .any(|n| (bus.frame(n).0 - ohne.frame(n).0).abs() > 0.001),
                "Hand muss tatsächlich den Klang ändern"
            );
            for n in 72960..pack.basis_frames {
                assert_eq!(bus.frame(n), ohne.frame(n), "Nach der Rückkehr {n}");
            }
            let (spur, w) = pack.pegelbericht.werte(24000).next().unwrap();
            assert_eq!(spur, 0);
            assert_eq!(w.schreiber, super::super::PegelSchreiber::Hand);
            assert!((w.ist - 0.6).abs() < 1e-6);
        }
        let master = crate::audio::mastermix::Mastermix::aus_befehlen([
            crate::commands::AudioBefehl::MasterFilter(
                crate::audio::dsp::Filterart::Sweep,
                -0.5,
                0.7,
            ),
        ]);
        let voll = pack
            .gemischt(
                &auftrag,
                super::super::Wahl {
                    bereich: None,
                    nur_spur: None,
                },
                &wunsch(Some(&master), None),
                &mut || false,
            )
            .unwrap();
        let bereich = super::super::Bereich {
            von_takt: 0.7,
            bis_takt: 1.5,
        };
        let teil = pack
            .gemischt(
                &auftrag,
                super::super::Wahl {
                    bereich: Some(bereich),
                    nur_spur: None,
                },
                &wunsch(Some(&master), Some(bereich)),
                &mut || false,
            )
            .unwrap();
        let von = (0.7 * 96000.0f64).round() as usize;
        let len = (0.8 * 96000.0f64).round() as usize;
        let differenz = teil.pcm[..len * 2]
            .iter()
            .zip(&voll.pcm[von * 2..(von + len) * 2])
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            differenz < 1e-6,
            "Master muss die tatsächliche Vorgeschichte erhalten: {differenz}"
        );
    }
    #[test]
    fn neutrale_audio_splitkante_behaelt_einen_originalcursor_und_eine_huelle() {
        let datei = wav();
        let p = projekt(&datei);
        let mut geteilt = p.clone();
        let i = geteilt
            .clips
            .iter()
            .position(|c| c.id.0 == "audioclip")
            .unwrap();
        let original = geteilt.clips[i].clone();
        let mut rechts = original.clone();
        geteilt.clips[i].duration = crate::projekt::MusicalTime::ticks(350);
        if let ClipContent::Audio {
            source_duration, ..
        } = &mut geteilt.clips[i].content
        {
            source_duration.0 = 350.0 / 960.0 * 0.5;
        }
        rechts.id = ObjectId("rechte-audio-haelfte".into());
        for (i, processing) in rechts.processing.iter_mut().enumerate() {
            processing.id = ObjectId(format!("rechte-audio-verarbeitung-{i}"));
        }
        if let ClipContent::Audio { warp, .. } = &mut rechts.content {
            for (i, marker) in warp.markers.iter_mut().enumerate() {
                marker.id = ObjectId(format!("rechter-audio-warp-{i}"));
            }
        }
        rechts.start = crate::projekt::MusicalTime::ticks(original.start.tick + 350);
        rechts.duration = crate::projekt::MusicalTime::ticks(350);
        if let ClipContent::Audio {
            source_start,
            source_duration,
            ..
        } = &mut rechts.content
        {
            source_start.0 += 350.0 / 960.0 * 0.5;
            source_duration.0 -= 350.0 / 960.0 * 0.5;
        }
        geteilt.clips.push(rechts);
        geteilt.validate().unwrap();
        let a = audio_abschnitte(&p, 48000).unwrap();
        let b = audio_abschnitte(&geteilt, 48000).unwrap();
        assert_eq!(
            a.len(),
            b.len(),
            "neutrale Stücke werden vor dem Instanzbeschnitt zusammengelegt"
        );
        for (a, b) in a.iter().zip(&b) {
            assert_eq!(a.clip, b.clip);
            assert_eq!(a.start_original, b.start_original);
            assert_eq!(a.laenge_original, b.laenge_original);
        }
        let pa = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let pb =
            crate::projekt::planung::compile_arrangement_pattern_plan(&geteilt, 48000).unwrap();
        let a = rendere(p.clone(), pa, &[], audio(&p), &[], false, &mut || false).unwrap();
        let b = rendere(
            geteilt.clone(),
            pb,
            &[],
            audio(&geteilt),
            &[],
            false,
            &mut || false,
        )
        .unwrap();
        for (a, b) in a.stems.iter().zip(&b.stems) {
            assert_eq!(a.pcm.frames(), b.pcm.frames());
            for n in 0..a.pcm.frames() {
                assert_eq!(a.pcm.frame(n), b.pcm.frame(n), "Splitframe {n}");
            }
        }
    }
    #[test]
    fn randhuelle_ist_ausserhalb_des_originals_stumm_ohne_unsigned_ueberlauf() {
        let kante = super::super::Kante {
            art: super::super::Kurve::Linear,
            n: 5,
        };
        assert_eq!(super::super::huellwert(9, 10, kante, kante), 0.2);
        for frame in [10, 11, usize::MAX] {
            assert_eq!(super::super::huellwert(frame, 10, kante, kante), 0.0);
        }
        assert_eq!(super::super::huellwert(0, 0, kante, kante), 0.0);
        let riesig = super::super::Kante {
            n: usize::MAX,
            ..kante
        };
        assert!(super::super::huellwert(9, 10, kante, riesig).is_finite());
    }
    #[test]
    fn fahnenwunsch_verlaengert_keinen_ruhenden_audio_pattern_gruppenstand_um_stumme_frames() {
        let datei = wav();
        let mut p = projekt(&datei);
        p.arrangements[0].length = crate::projekt::MusicalTime::ticks(11000);
        p.validate().unwrap();
        let plan = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let frames = plan.frames as usize;
        assert_ne!(
            frames % BLOCK,
            0,
            "Kontrolle muss eine echte Restblockkante besitzen"
        );
        let ohne = rendere(p.clone(), plan, &[], audio(&p), &[], false, &mut || false).unwrap();
        let plan = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let mit = rendere(p.clone(), plan, &[], audio(&p), &[], true, &mut || false).unwrap();
        assert_eq!(ohne.frames, frames);
        assert_eq!(
            mit.frames, frames,
            "Ruhender Graph darf keine stummen Frames anhängen"
        );
        for (a, b) in ohne.stems.iter().zip(&mit.stems) {
            assert_eq!(a.pcm.frames(), b.pcm.frames());
            for n in 0..frames {
                assert_eq!(a.pcm.frame(n), b.pcm.frame(n), "Frame {n}");
            }
        }
    }

    #[test]
    fn freeze_float_stem_bewahrt_jeden_frame_auch_an_den_kanten() {
        freeze_pcm_rueckweg(false, false, false);
    }
    #[test]
    fn freeze_float_stem_bewahrt_die_tatsaechliche_kanaleffektfahne() {
        freeze_pcm_rueckweg(true, false, false);
    }
    #[test]
    fn freeze_float_stem_bewahrt_fahne_und_zeitlage_ueber_echten_temposprung() {
        freeze_pcm_rueckweg(true, true, false);
    }
    #[test]
    fn auftauen_bewahrt_die_echte_stereomischung_mit_weiterverwendetem_stem() {
        freeze_pcm_rueckweg(false, false, true);
    }
    fn freeze_pcm_rueckweg(mit_fahne: bool, mit_tempo: bool, mit_alias: bool) {
        let datei = wav();
        let mut p = projekt(&datei);
        let track = ObjectId("aussen-spur".into());
        if mit_tempo {
            p.tempo.0.push(crate::projekt::zeit::TempoPoint {
                at: crate::projekt::MusicalTime::ticks(3840),
                bpm: 60.0,
            });
        }
        for c in &mut p.clips {
            c.fades.minimum_ms = 5.0;
        }
        if mit_fahne {
            p.arrangements[0].length = crate::projekt::MusicalTime::ticks(11000);
        }
        let kanal = &mut p.tracks.iter_mut().find(|t| t.id == track).unwrap().channel;
        kanal.gain_db = -3.0;
        kanal.pan = 0.25;
        kanal.trim_db = -2.0;
        if mit_fahne {
            kanal.effects.push(crate::projekt::Effect {
                id: ObjectId("freeze-echo".into()),
                kind: crate::projekt::EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.8,
                beats: 2.0,
                length: 0.7,
                damping: 0.3,
                parameters: crate::projekt::Parameters::new(),
            });
        }
        p.validate().unwrap();
        let original = p.clone();
        let auftrag = super::super::Auftrag {
            tempo: 120.0,
            abtastrate: 48000,
            clips: Vec::new(),
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let mut export = wunsch(None, None);
        export.fahne = mit_fahne;
        let render = |p: &Project, nur_spur| {
            // Genau der produktive kanonische Adapter: aktuelle Cut-Sicht in
            // eine Kopie vereinigen, erst danach Quellen und Plan vorbereiten.
            let mut p = p.clone();
            let sicht = crate::projekt::migration::export_cut_v2(&p).unwrap();
            let name = p.name.clone();
            crate::projekt::migration::merge_cut_v2(&mut p, &sicht, &name).unwrap();
            let plan =
                crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
            rendere(p.clone(), plan, &[], audio(&p), &[], mit_fahne, &mut || {
                false
            })
            .unwrap()
            .gemischt(
                &auftrag,
                super::super::Wahl {
                    bereich: None,
                    nur_spur,
                },
                &export,
                &mut || false,
            )
            .unwrap()
        };
        let vorher = render(&p, Some(0));
        assert!(vorher.pcm.iter().any(|v| v.abs() > 0.01));
        if mit_fahne {
            let basis = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000)
                .unwrap()
                .frames as usize;
            assert!(
                vorher.pcm[basis * 2..].iter().any(|v| v.abs() > 0.001),
                "Die Kontrolle braucht eine tatsächlich hörbare Fahne hinter der Originalkante"
            );
        }
        let stem = datei.ordner.join("freeze-float.wav");
        super::super::schreibe_wav(&stem, &vorher.pcm, 48000).unwrap();
        super::super::einfrieren(&mut p, &track, &stem, vorher.frames as f64 / 48000.0).unwrap();
        p.validate().unwrap();
        let sicht = crate::projekt::migration::export_cut_v2(&p).unwrap();
        assert_eq!(
            sicht["spuren"][0]["eingefroren"], true,
            "Auch eine eingefrorene Gruppe sperrt ihre Originalregler"
        );
        assert!(
            sicht["gruppen"].as_array().unwrap().is_empty(),
            "Ersetzte Originalgruppen sind keine bedienbaren Kacheln"
        );
        assert!(
            sicht["eingefroren"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["id"] == "aussen")
        );
        let nachher = render(&p, Some(0));
        assert_eq!(
            vorher.frames, nachher.frames,
            "Freeze darf auch keine stummen Frames anhängen"
        );
        let abweichung = (0..vorher.pcm.len().max(nachher.pcm.len()))
            .map(|i| {
                (vorher.pcm.get(i).copied().unwrap_or(0.0)
                    - nachher.pcm.get(i).copied().unwrap_or(0.0))
                .abs()
            })
            .fold(0.0f32, f32::max);
        assert!(
            abweichung <= 1e-6,
            "Freeze-Rückweg mit Fahne={mit_fahne} verändert tatsächliches PCM um {abweichung}; vorher {} Frames, nachher {}",
            vorher.frames,
            nachher.frames
        );
        if mit_alias {
            let mut alias_track = p.tracks.iter().find(|t| t.id == track).unwrap().clone();
            alias_track.id = ObjectId("stem-weiterverwenden-spur".into());
            alias_track.channel = crate::projekt::ChannelSettings::default();
            alias_track.content = TrackContent::Audio;
            let mut alias = p
                .clips
                .iter()
                .find(|c| c.id.0 == "aussen-spur:freeze:clip")
                .unwrap()
                .clone();
            let quelle = match &alias.content {
                ClipContent::Audio { source_id, .. } => source_id.clone(),
                _ => panic!("Freeze muss den echten Stem lesen"),
            };
            alias.id = ObjectId("stem-weiterverwenden-clip".into());
            alias.track_id = alias_track.id.clone();
            p.arrangements[0].track_ids.push(alias_track.id.clone());
            p.tracks.push(alias_track);
            p.clips.push(alias.clone());
            p.validate().unwrap();
            let mit_stem = render(&p, None);
            super::super::auftauen(&mut p, &track).unwrap();
            p.validate().unwrap();
            assert!(p.sources.iter().any(|s| s.id == quelle));
            assert_eq!(p.clips.iter().find(|c| c.id == alias.id), Some(&alias));
            let aufgetaut = render(&p, None);
            assert_eq!(mit_stem.frames, aufgetaut.frames);
            let diff = mit_stem
                .pcm
                .iter()
                .zip(&aufgetaut.pcm)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(
                diff <= 1e-6,
                "Weiterverwendeter Stem nach Auftauen verändert Stereo-PCM um {diff}"
            );
        } else {
            super::super::auftauen(&mut p, &track).unwrap();
            assert_eq!(
                p, original,
                "Auftauen muss auch die ursprüngliche Arrangementlänge wiederherstellen"
            );
        }
    }
    #[test]
    fn freeze_abschnitt_ersetzt_alle_originalen_audio_und_patterninstanzen() {
        let datei = wav();
        let mut p = projekt(&datei);
        let track = ObjectId("aussen-spur".into());
        let vorher = p.clone();
        let quelle = super::super::einfrieren(&mut p, &track, &datei.pfad, 1.0).unwrap();
        assert!(
            matches!(&p.sources.iter().find(|s| s.id == quelle).unwrap().origin,crate::projekt::SourceOrigin::Derived {source_ids,..} if source_ids == &vec![ObjectId("quelle".into())])
        );
        p.validate().unwrap();
        let plan = crate::projekt::planung::compile_arrangement_pattern_plan(&p, 48000).unwrap();
        assert!(
            plan.mix_noten.is_empty(),
            "Eingefrorene Gruppen-Noten dürfen nicht zum Stem hinzu erklingen"
        );
        let abschnitte = audio_abschnitte(&p, 48000).unwrap();
        assert_eq!(
            abschnitte.len(),
            1,
            "Nur der Freeze-Stem, keine ursprünglichen inneren Audios"
        );
        assert!(abschnitte[0].adresse.pfad.is_empty());
        let graph = Gruppenbus::neu(&p, 48000, plan.arrangement_automation.clone(), &[]).unwrap();
        assert_eq!(
            graph.anzahl(),
            1,
            "Keine ursprünglichen inneren Instrument-/Audiobusse"
        );
        super::super::auftauen(&mut p, &track).unwrap();
        assert_eq!(
            p, vorher,
            "Auftauen stellt ursprüngliche Gruppen, Noten und Quellen wieder her"
        );
    }
    #[test]
    fn freeze_reine_pattern_gruppe_sichert_erzeugte_herkunft_und_taut_exakt_auf() {
        let datei = wav();
        let mut p = projekt(&datei);
        p.sources.clear();
        p.clips
            .retain(|c| !matches!(&c.content, ClipContent::Audio { .. }));
        p.validate().unwrap();
        let vorher = p.clone();
        let track = ObjectId("aussen-spur".into());
        let quelle = super::super::einfrieren(&mut p, &track, &datei.pfad, 1.0).unwrap();
        p.validate().unwrap();
        let source = p.sources.iter().find(|s| s.id == quelle).unwrap();
        let crate::projekt::SourceOrigin::Generated {
            operation,
            parameters,
        } = &source.origin
        else {
            panic!("Eine Synthquelle braucht erzeugte Herkunft")
        };
        assert_eq!(operation, "freeze");
        assert_eq!(parameters["projectId"], serde_json::json!(p.id));
        assert_eq!(parameters["trackId"], serde_json::json!(track));
        assert_eq!(parameters["clipIds"], serde_json::json!(["aussen"]));
        let bytes = serde_json::to_vec(&p).unwrap();
        let mut geladen: Project = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(geladen, p);
        geladen.validate().unwrap();
        let plan =
            crate::projekt::planung::compile_arrangement_pattern_plan(&geladen, 48000).unwrap();
        assert!(plan.mix_noten.is_empty());
        assert_eq!(audio_abschnitte(&geladen, 48000).unwrap().len(), 1);
        super::super::auftauen(&mut geladen, &track).unwrap();
        assert_eq!(geladen, vorher);
        assert!(
            !crate::projekt::planung::compile_arrangement_pattern_plan(&geladen, 48000)
                .unwrap()
                .mix_noten
                .is_empty()
        );
    }

    /// Live-Kette nur ohne klingende Effekte: Die Live-Kette läge hinter dem Stem, die behaltene vor den Effekten.
    /// Ohne Effekt (und ohne Kette im Stem) darf sie live; ein klingendes Echo, ein klingender Kompressor oder ein
    /// Effekt mit Mix 0 (eine Bahn könnte ihn hörbar machen) sperren sie mit einem Satz. Kontrolle: Ein umgangener
    /// und ein ausgeschalteter Effekt klingen nicht und sperren nichts; eine Kette im Stem sperrt mit ihrem eigenen
    /// Satz.
    #[test]
    fn die_live_kette_gilt_nur_ohne_klingende_effekte() {
        let effekt = |kind, mix| crate::projekt::Effect {
            id: ObjectId("fx".into()),
            kind,
            enabled: true,
            bypassed: false,
            mix,
            beats: 0.125,
            length: 0.5,
            damping: 0.3,
            parameters: crate::projekt::Parameters::new(),
        };
        let mut c = crate::projekt::ChannelSettings::default();
        assert_eq!(kette_live_gesperrt(&c), None, "ohne Effekt: live");
        for (kind, mix) in [
            (crate::projekt::EffectKind::Echo, 0.6),
            (crate::projekt::EffectKind::Compressor, 1.0),
            (crate::projekt::EffectKind::Hall, 0.0),
        ] {
            c.effects = vec![effekt(kind, mix)];
            assert_eq!(
                kette_live_gesperrt(&c),
                Some(KETTE_VOR_EFFEKTEN),
                "{kind:?} mit Mix {mix} klingt (oder kann klingen)"
            );
        }
        c.effects = vec![effekt(crate::projekt::EffectKind::Echo, 0.6)];
        c.effects[0].bypassed = true;
        assert_eq!(kette_live_gesperrt(&c), None, "umgangen klingt nicht");
        c.effects[0].bypassed = false;
        c.effects[0].enabled = false;
        assert_eq!(kette_live_gesperrt(&c), None, "aus klingt nicht");
        c.effects.clear();
        c.eq[0] = 0.3;
        assert_eq!(kette_live_gesperrt(&c), Some(KETTE_IM_STEM));
    }
}
