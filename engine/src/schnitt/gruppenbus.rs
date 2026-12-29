use crate::audio::arrangementkanal::{KanonischerKanal, effekt_aktiv};
use crate::projekt::navigation::{Instanzschritt, ebene};
use crate::projekt::planung::{ArrangementAutomation, InstrumentBusAdresse, TempoIndex};
use crate::projekt::{ChannelSettings, ClipContent, MusicalTime, ObjectId, Project, TrackContent};

#[derive(Debug, Clone)]
pub(crate) struct KanonischeHand {
    pub track: ObjectId,
    pub hand: super::PegelHand,
}

#[derive(Debug)]
struct PegelBahnBericht {
    anfang: MusicalTime,
    ende: MusicalTime,
    punkte: Box<[crate::projekt::planung::ArrangementPunkt]>,
}
#[derive(Debug)]
struct SpurPegelBericht {
    spur: u16,
    hand: Option<super::PegelHand>,
    bahnen: Box<[PegelBahnBericht]>,
}
/// Beschreibt fertig gerechnetes PCM; ist keine zusätzliche Audio-Stufe.
#[derive(Debug)]
pub(crate) struct PegelBericht {
    spuren: Box<[SpurPegelBericht]>,
    uhr: TempoIndex,
    rate: u32,
    je_takt: f64,
}
impl PegelBericht {
    pub(crate) fn reserve(p: &Project, plan: &crate::projekt::planung::PatternPreviewPlan) -> u64 {
        let bahn = std::mem::size_of::<PegelBahnBericht>() as u64;
        let punkt = std::mem::size_of::<crate::projekt::planung::ArrangementPunkt>() as u64;
        let frei = p
            .automation
            .iter()
            .filter(|a| a.enabled && a.parameter == "spurPegel")
            .map(|a| bahn + a.points.len() as u64 * punkt)
            .sum::<u64>();
        let gebunden = plan
            .arrangement_automation
            .iter()
            .filter(|a| a.pfad.is_empty() && a.parameter == "spurPegel")
            .map(|a| bahn + a.punkte.len() as u64 * punkt)
            .sum::<u64>();
        let freie_rhythmusbahn = p.automation.iter().any(|lane| {
            if !lane.enabled
                || !lane
                    .rhythmus
                    .as_ref()
                    .is_some_and(|rhythmus| rhythmus.tiefe > 0.0)
            {
                return false;
            }
            let gebunden = p.patterns.iter().any(|pattern| pattern.automation_ids.contains(&lane.id))
                || p.clips.iter().any(|clip| matches!(&clip.content, ClipContent::Automation { automation_id, .. } if automation_id == &lane.id));
            !gebunden
        });
        let rhythmus_extra = if freie_rhythmusbahn {
            262_144u64 * punkt
        } else {
            0
        };
        std::mem::size_of::<Self>() as u64
            + TempoIndex::heap_bytes_fuer(&p.tempo)
            + p.tracks.len() as u64 * std::mem::size_of::<SpurPegelBericht>() as u64
            + frei
            + gebunden
            + rhythmus_extra
    }
    pub(crate) fn bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64 + self.uhr.heap_bytes()
            + self.spuren.len() as u64 * std::mem::size_of::<SpurPegelBericht>() as u64
            + self.spuren.iter().map(|s| {
                s.bahnen.len() as u64 * std::mem::size_of::<PegelBahnBericht>() as u64
                    + s.bahnen.iter().map(|b| b.punkte.len() as u64 * std::mem::size_of::<crate::projekt::planung::ArrangementPunkt>() as u64).sum::<u64>()
            }).sum::<u64>()
    }
    /// Trägt diese Root-Audiospur eine Pegelfahrt? Die Live-Tafel lässt eine Hand nur dort zu.
    pub(crate) fn hat_spur(&self, spur: u16) -> bool {
        self.spuren.iter().any(|s| s.spur == spur)
    }
    pub(crate) fn werte(&self, frame: u64) -> impl Iterator<Item = (u16, super::Wirksam)> + '_ {
        let zeit = self
            .uhr
            .musical_at_seconds(frame as f64 / f64::from(self.rate))
            .ok();
        let frame = usize::try_from(frame).ok();
        self.spuren.iter().filter_map(move |s| {
            let (zeit, frame) = (zeit?, frame?);
            let fahrt = s
                .bahnen
                .iter()
                .filter(|b| zeit >= b.anfang && zeit < b.ende)
                .filter_map(|b| automationswert(&b.punkte, zeit).map(|v| v as f32))
                .reduce(|a, b| a * b)?;
            Some((
                s.spur,
                super::hand_wirksam(fahrt, frame, self.je_takt, s.hand),
            ))
        })
    }
}

const MAX_BUSSE: usize = 256;
struct Kante {
    eltern: usize,
    von: i64,
    bis: i64,
    start: i64,
    laenge: usize,
    ein: super::Kante,
    aus: super::Kante,
    gain: f32,
}
struct Bus {
    adresse: InstrumentBusAdresse,
    kanal: KanonischerKanal,
    basis: ChannelSettings,
    hoerbar: bool,
    kante: Option<Kante>,
    root: Option<usize>,
    vor_fader: bool,
    eingefroren: bool,
    hand: Option<super::PegelHand>,
    fx_automation: Vec<FxAutomation>,
}

struct FxAutomation {
    effect_id: ObjectId,
    parameter: String,
    basis: f64,
    bahnen: Vec<usize>,
    /// Die Punkte stehen in Oktaven: Filterfahrten einer Sequenzerspur klingen wie live.
    oktaven: bool,
}

fn mix_bahn_aktiv(
    automation: &[ArrangementAutomation],
    track: &ObjectId,
    pfad: &[Instanzschritt],
    effekt: &ObjectId,
) -> bool {
    automation.iter().any(|lane| {
        lane.track == *track
            && lane.pfad == pfad
            && lane.effect_id.as_ref() == Some(effekt)
            && lane.parameter == "mix"
            && lane.punkte.iter().any(|punkt| punkt.wert > 0.0)
    })
}

fn vorbereitete_mix_ids(
    channel: &ChannelSettings,
    automation: &[ArrangementAutomation],
    track: &ObjectId,
    pfad: &[Instanzschritt],
) -> Vec<ObjectId> {
    channel
        .effects
        .iter()
        .filter(|effect| {
            effect.mix == 0.0
                && effekt_aktiv(channel, effect, || {
                    mix_bahn_aktiv(automation, track, pfad, &effect.id)
                })
        })
        .map(|effect| effect.id.clone())
        .collect()
}

fn aktive_fx_anzahl(
    channel: &ChannelSettings,
    automation: &[ArrangementAutomation],
    track: &ObjectId,
    pfad: &[Instanzschritt],
) -> usize {
    channel
        .effects
        .iter()
        .filter(|effect| {
            effekt_aktiv(channel, effect, || {
                mix_bahn_aktiv(automation, track, pfad, &effect.id)
            })
        })
        .count()
}

/// Derselbe sichtbare Bus-/Instanzweg wie `entfalte`, aber ohne einen
/// `KanonischerKanal` oder Effekt-DSP zu bauen. Das Arrangementbudget wird
/// vollstaendig geprueft, bevor die erste Echo-/Hall-Instanz allokiert wird.
fn fx_budget_vorab(
    p: &Project,
    pfad: &[Instanzschritt],
    automation: &mut Vec<ArrangementAutomation>,
    rhythmus_punkte: &mut usize,
    instanzen: &mut usize,
) -> Result<usize, String> {
    let sicht = ebene(p, pfad)?;
    let Some(fenster) = &sicht.globales_fenster else {
        return Ok(0);
    };
    for lane in p
        .automation
        .iter()
        .filter(|lane| lane.enabled && !lane.points.is_empty())
    {
        let gebunden = p.patterns.iter().any(|pattern| pattern.automation_ids.contains(&lane.id))
            || p.clips.iter().any(|clip| matches!(&clip.content, ClipContent::Automation { automation_id, .. } if automation_id == &lane.id));
        if gebunden || !sicht.spuren.iter().any(|track| track.id == lane.target_id) {
            continue;
        }
        let rhythmisch = lane
            .rhythmus
            .as_ref()
            .is_some_and(|rhythmus| rhythmus.tiefe > 0.0);
        let punkt_limit = if rhythmisch {
            262_144usize.saturating_sub(*rhythmus_punkte)
        } else {
            usize::MAX
        };
        let punkte = crate::projekt::automation::instanzpunkte(
            lane,
            MusicalTime::ZERO,
            fenster.ende,
            sicht.global_versatz,
            fenster.start,
            fenster.ende,
            punkt_limit,
        )?;
        if rhythmisch {
            *rhythmus_punkte = (*rhythmus_punkte)
                .checked_add(punkte.len())
                .filter(|count| *count <= 262_144)
                .ok_or("Rhythmusautomation ueberschreitet 262144 Stuetzpunkte je Plan")?;
        }
        automation.push(ArrangementAutomation {
            track: lane.target_id.clone(),
            effect_id: lane.effect_id.clone(),
            rhythmisch,
            pfad: pfad.to_vec(),
            parameter: lane.parameter.clone(),
            anfang: fenster.start,
            ende: fenster.ende,
            punkte,
        });
    }
    let mut anzahl = 0usize;
    for track in sicht.spuren.iter().filter(|track| {
        matches!(
            &track.content,
            TrackContent::Audio | TrackContent::Instrument { .. }
        )
    }) {
        let basis = if crate::schnitt::ist_eingefroren(p, &track.id) {
            ChannelSettings {
                mute: track.channel.mute,
                solo: track.channel.solo,
                ..ChannelSettings::default()
            }
        } else {
            track.channel.clone()
        };
        anzahl += aktive_fx_anzahl(&basis, automation, &track.id, pfad);
        if anzahl > 32 {
            return Err(
                "Arrangement ueberschreitet 32 aktive Kanal-Effekte; Teilbereiche vorrechnen"
                    .into(),
            );
        }
    }
    for clip in &sicht.clips {
        let ClipContent::Arrangement { repeats, .. } = clip.clip.content else {
            continue;
        };
        if clip.clip.is_frozen_original() || clip.globales_fenster.is_none() {
            continue;
        }
        for repeat in 0..repeats {
            *instanzen = (*instanzen)
                .checked_add(1)
                .filter(|count| *count <= super::arrangement::MAX_ABSCHNITTE)
                .ok_or("Zu viele tatsaechliche Gruppeninstanzen")?;
            let mut next = pfad.to_vec();
            next.push(Instanzschritt {
                clip: clip.clip.id.clone(),
                wiederholung: repeat,
            });
            anzahl += fx_budget_vorab(p, &next, automation, rhythmus_punkte, instanzen)?;
            if anzahl > 32 {
                return Err(
                    "Arrangement ueberschreitet 32 aktive Kanal-Effekte; Teilbereiche vorrechnen"
                        .into(),
                );
            }
        }
    }
    Ok(anzahl)
}

/// Exakte Zahl der FX-Instanzen fuer die Schnitt-/Broker-Vorpruefung. Sie
/// verwendet denselben sichtbaren Instanzweg und dieselbe expandierte
/// Mix-Bahnaktivierung wie der Gruppenbus, bleibt aber vor DSP- und PCM-Bau.
pub(crate) fn effekt_budget_vorab(
    p: &Project,
    bereits_geplant: &[ArrangementAutomation],
) -> Result<usize, String> {
    let mut automation = bereits_geplant.to_vec();
    let mut rhythmus_punkte = automation
        .iter()
        .filter(|lane| lane.rhythmisch)
        .try_fold(0usize, |summe, lane| summe.checked_add(lane.punkte.len()))
        .filter(|anzahl| *anzahl <= 262_144)
        .ok_or("Rhythmusautomation ueberschreitet 262144 Stuetzpunkte je Plan")?;
    let mut instanzen = 0;
    fx_budget_vorab(
        p,
        &[],
        &mut automation,
        &mut rhythmus_punkte,
        &mut instanzen,
    )
}

#[derive(Debug)]
pub(crate) struct RootBus {
    pub track: ObjectId,
    pub channel: ChannelSettings,
    pub eingefroren: bool,
    pub enabled: bool,
    pub vor_fader: bool,
    /// Index der Root-Audiospur ohne Deck-Bindung in der Schnittsicht.
    pub spur: Option<u16>,
}
pub(crate) struct Gruppenbus {
    busse: Vec<Bus>,
    reihenfolge: Vec<usize>,
    pub roots: Vec<RootBus>,
    automation: Vec<ArrangementAutomation>,
    rhythmus_punkte: usize,
    uhr: TempoIndex,
    tempo: Vec<(u64, f64)>,
    tempo_index: usize,
    /// Der Frame, der als nächster kommt; ein anderer heisst: Hier beginnt ein Lauf.
    folgeframe: Option<u64>,
    rate: u32,
    je_takt: f64,
    summen: Vec<(f32, f32)>,
    detektoren: Vec<(f32, f32)>,
}
fn kurve(s: &str) -> super::Kurve {
    match s {
        "equalPower" => super::Kurve::EqualPower,
        "sKurve" => super::Kurve::SKurve,
        _ => super::Kurve::Linear,
    }
}

/// Regler mit mehreren Schreibweisen bleiben ein physischer Regler.
fn kanalparameter(parameter: &str) -> &str {
    match parameter {
        "linearGain" | "linear_gain" | "gain" | "gainDb" | "gain_db" => "gain",
        "filterPosition" | "filter_position" => "filter",
        _ => parameter,
    }
}

/// Im Worker nach dem Entfalten: kein Listenletzter als heimlicher Schreiber.
/// Halboffene Fenster duerfen aneinandergrenzen; spurPegel bleibt multiplikativ.
fn eindeutige_automation(automation: &[ArrangementAutomation]) -> Result<(), String> {
    let mut bahnen = automation
        .iter()
        .filter(|a| {
            !a.punkte.is_empty()
                && a.anfang < a.ende
                && (a.effect_id.is_some() || a.parameter != "spurPegel")
        })
        .collect::<Vec<_>>();
    let ziel = |a: &ArrangementAutomation, b: &ArrangementAutomation| {
        a.track
            .0
            .cmp(&b.track.0)
            .then_with(|| {
                a.pfad
                    .iter()
                    .map(|s| (&s.clip.0, s.wiederholung))
                    .cmp(b.pfad.iter().map(|s| (&s.clip.0, s.wiederholung)))
            })
            .then_with(|| {
                a.effect_id
                    .as_ref()
                    .map(|id| &id.0)
                    .cmp(&b.effect_id.as_ref().map(|id| &id.0))
            })
            .then_with(|| kanalparameter(&a.parameter).cmp(kanalparameter(&b.parameter)))
    };
    bahnen.sort_by(|a, b| ziel(a, b).then(a.anfang.cmp(&b.anfang)));
    for paar in bahnen.windows(2) {
        let (a, b) = (paar[0], paar[1]);
        if ziel(a, b).is_eq() && b.anfang < a.ende {
            return Err(format!(
                "Mehrdeutige Kanalautomation fuer Spur {} ({}) — ueberlappende Bahnen desselben Reglers; eine Bahn deaktivieren oder die Fenster trennen",
                a.track.0,
                kanalparameter(&a.parameter)
            ));
        }
    }
    Ok(())
}
impl Gruppenbus {
    pub(crate) fn neu(
        p: &Project,
        rate: u32,
        automation: Vec<ArrangementAutomation>,
        haende: &[KanonischeHand],
    ) -> Result<Self, String> {
        p.validate()?;
        let uhr = TempoIndex::new(&p.tempo, rate).map_err(|e| e.to_string())?;
        let tempo = p
            .tempo
            .0
            .iter()
            .map(|t| Ok((uhr.frame_at(t.at).map_err(|e| e.to_string())?, t.bpm)))
            .collect::<Result<Vec<_>, String>>()?;
        let rhythmus_punkte = automation
            .iter()
            .filter(|lane| lane.rhythmisch)
            .try_fold(0usize, |summe, lane| summe.checked_add(lane.punkte.len()))
            .filter(|anzahl| *anzahl <= 262_144)
            .ok_or("Rhythmusautomation ueberschreitet 262144 Stuetzpunkte je Plan")?;
        effekt_budget_vorab(p, &automation)?;
        let mut g = Self {
            busse: Vec::new(),
            reihenfolge: Vec::new(),
            roots: Vec::new(),
            automation,
            rhythmus_punkte,
            uhr,
            tempo,
            tempo_index: 0,
            folgeframe: None,
            rate,
            je_takt: super::samples_je_takt(p.tempo.0[0].bpm, rate)
                .ok_or("Ungültige Referenzuhr der Hand")?,
            summen: Vec::new(),
            detektoren: Vec::new(),
        };
        g.entfalte(p, &[], None, rate)?;
        // Ein unbekanntes Ziel wird gemeldet, nicht still übergangen. `entfalte` nimmt nur Bahnen, deren Ziel eine
        // Spur der Sicht ist; eine Pegelfahrt auf etwas, das keine Spur des Projekts ist (die Prüfung des Dokuments
        // verlangt nur eine vorhandene Kennung — ein Clip, ein Deck, der Master), fiele hier wortlos weg und wäre
        // unhörbar.
        if let Some(lane) = p.automation.iter().find(|a| {
            a.enabled
                && !a.points.is_empty()
                && a.parameter == "spurPegel"
                && !p.tracks.iter().any(|t| t.id == a.target_id)
        }) {
            return Err(format!(
                "Die Pegelfahrt {} zielt auf {}, und das ist keine Spur des Projekts — sie wäre unhörbar",
                lane.id.0, lane.target_id.0
            ));
        }
        // Ein Freeze-Stem trägt diese Bahnen bereits. Entfernen vor Validierung
        // und Auswertung verhindert eine zweite Automation auf allen Parametern.
        g.automation.retain(|a| {
            !g.busse
                .iter()
                .any(|b| b.eingefroren && b.adresse.track == a.track && b.adresse.pfad == a.pfad)
        });
        eindeutige_automation(&g.automation)?;
        for h in haende {
            let b = g
                .busse
                .iter_mut()
                .find(|b| {
                    b.root.is_some() && b.adresse.track == h.track && b.adresse.pfad.is_empty()
                })
                .ok_or("Die Hand gehört zu keiner Root-Spur")?;
            if b.eingefroren {
                return Err("Eine eingefrorene Spur erhält keine Hand".into());
            }
            if b.hand.is_some() {
                return Err("Mehrere Hände gehören zu derselben Spur".into());
            }
            if !g.automation.iter().any(|a| {
                a.track == h.track
                    && a.pfad.is_empty()
                    && a.parameter == "spurPegel"
                    && !a.punkte.is_empty()
            }) {
                return Err("Die Hand braucht eine aktive Pegelfahrt".into());
            }
            b.hand = Some(super::PegelHand::neu(
                f64::from(h.hand.wert),
                h.hand.von,
                h.hand.bis,
            )?);
        }
        let effects = g
            .busse
            .iter()
            .map(|b| aktive_fx_anzahl(&b.basis, &g.automation, &b.adresse.track, &b.adresse.pfad))
            .sum::<usize>();
        if effects > 32 {
            return Err(
                "Arrangement überschreitet 32 aktive Kanal-Effekte; Teilbereiche vorrechnen".into(),
            );
        }
        for a in &g.automation {
            if a.punkte
                .iter()
                .any(|p| !p.wert.is_finite() || !(p.wert as f32).is_finite())
            {
                return Err("Kanalautomation überschreitet den endlichen Audiobereich".into());
            }
            if let Some(effect_id) = &a.effect_id {
                let effect = g
                    .busse
                    .iter()
                    .find(|b| b.adresse.track == a.track && b.adresse.pfad == a.pfad)
                    .and_then(|b| b.basis.effects.iter().find(|e| &e.id == effect_id))
                    .ok_or("Effektautomation findet ihren Effekt nicht im Zielbus")?;
                let (min, max) =
                    crate::projekt::effekt_parameter::automationsbereich(effect.kind, &a.parameter)
                        .ok_or("Effektautomation hat keinen passenden Klangparameter")?;
                if a.punkte
                    .iter()
                    .any(|punkt| !(min..=max).contains(&punkt.wert))
                {
                    return Err("Effektautomation ueberschreitet den Parameterbereich".into());
                }
            }
            let getragen = if a.effect_id.is_some() {
                true
            } else {
                matches!(
                    a.parameter.as_str(),
                    "spurPegel"
                        | "linearGain"
                        | "linear_gain"
                        | "gain"
                        | "gainDb"
                        | "gain_db"
                        | "pan"
                        | "filter"
                        | "filterPosition"
                        | "filter_position"
                )
            };
            if !getragen {
                return Err(format!(
                    "Arrangement-Automation {} wird von keinem Kanalparameter getragen",
                    a.parameter
                ));
            }
            if let Some(effect_id) = &a.effect_id
                && !g.busse.iter().any(|b| {
                    b.adresse.track == a.track
                        && b.adresse.pfad == a.pfad
                        && b.basis.effects.iter().any(|effect| &effect.id == effect_id)
                })
            {
                return Err(format!(
                    "Effektautomation {} findet Effekt {} nicht im Zielbus",
                    a.parameter, effect_id.0
                ));
            }
        }
        for (index, lane) in g.automation.iter_mut().enumerate() {
            let Some(effect_id) = &lane.effect_id else {
                continue;
            };
            let oktaven = crate::audio::effektfolge::effekt_in_oktaven(&lane.parameter)
                && p.tracks.iter().any(|t| {
                    t.id == lane.track && matches!(t.content, TrackContent::Instrument { .. })
                });
            if oktaven {
                for punkt in &mut lane.punkte {
                    punkt.wert = punkt.wert.max(f64::MIN_POSITIVE).log2();
                }
            }
            let bus = g
                .busse
                .iter_mut()
                .find(|b| b.adresse.track == lane.track && b.adresse.pfad == lane.pfad)
                .ok_or("Effektautomation findet ihren Zielbus nicht")?;
            let effect = bus
                .basis
                .effects
                .iter()
                .find(|e| &e.id == effect_id)
                .ok_or("Effektautomation findet ihren Effekt nicht")?;
            let basis = match lane.parameter.as_str() {
                "mix" => effect.mix,
                "damping" => effect.damping,
                name => effect
                    .parameters
                    .get(name)
                    .and_then(serde_json::Value::as_f64)
                    .ok_or("Effektautomation findet ihren statischen Basiswert nicht")?,
            };
            if let Some(ziel) = bus
                .fx_automation
                .iter_mut()
                .find(|ziel| ziel.effect_id == *effect_id && ziel.parameter == lane.parameter)
            {
                ziel.bahnen.push(index);
            } else {
                bus.fx_automation.push(FxAutomation {
                    effect_id: effect_id.clone(),
                    parameter: lane.parameter.clone(),
                    basis,
                    bahnen: vec![index],
                    oktaven,
                });
            }
        }
        g.verbinde_sidechains()?;
        for b in &mut g.busse {
            b.vor_fader = b.root.is_some()
                && !p.tracks.iter().flat_map(|t| &t.channel.effects).any(|e| {
                    e.kind == crate::projekt::EffectKind::Compressor
                        && e.parameters
                            .get("sidechainTrackId")
                            .and_then(serde_json::Value::as_str)
                            == Some(b.adresse.track.0.as_str())
                })
                && !g.automation.iter().any(|a| {
                    a.track == b.adresse.track
                        && a.pfad == b.adresse.pfad
                        && matches!(
                            a.parameter.as_str(),
                            "spurPegel"
                                | "linearGain"
                                | "linear_gain"
                                | "gain"
                                | "gainDb"
                                | "gain_db"
                                | "pan"
                        )
                });
            if let Some(i) = b.root {
                g.roots[i].vor_fader = b.vor_fader;
            }
        }
        g.summen = vec![(0.0, 0.0); g.busse.len()];
        g.detektoren = vec![(0.0, 0.0); g.busse.len()];
        Ok(g)
    }

    fn verbinde_sidechains(&mut self) -> Result<(), String> {
        let mut kanten = Vec::new();
        for target in 0..self.busse.len() {
            if let Some(kante) = &self.busse[target].kante {
                kanten.push((target, kante.eltern));
            }
            let bindungen = self.busse[target]
                .basis
                .effects
                .iter()
                .filter(|effect| effect.kind == crate::projekt::EffectKind::Compressor)
                .map(|effect| {
                    Ok((
                        effect.id.clone(),
                        crate::projekt::effekt_parameter::kompressor_parameter(effect)?
                            .sidechain_track_id,
                    ))
                })
                .collect::<Result<Vec<_>, String>>()?;
            for (effect, source) in bindungen {
                let Some(source) = source else { continue };
                let index = self
                    .busse
                    .iter()
                    .position(|b| b.adresse.pfad.is_empty() && b.adresse.track == source)
                    .ok_or("Sidechain-Quellbus fehlt im Arrangementgraph")?;
                self.busse[target].kanal.verbinde_sidechain(&effect, index);
                kanten.push((index, target));
            }
        }
        // Stabile topologische Folge mit Gruppen- und Detektorkanten. Der
        // Abtastschritt liest so immer denselben Frame, nie den vorherigen.
        let mut geordnet = Vec::with_capacity(self.busse.len());
        while geordnet.len() < self.busse.len() {
            let next = self
                .reihenfolge
                .iter()
                .copied()
                .find(|index| {
                    !geordnet.contains(index)
                        && kanten
                            .iter()
                            .all(|(source, target)| target != index || geordnet.contains(source))
                })
                .ok_or("Sidechain-Signalgraph enthaelt einen Zyklus")?;
            geordnet.push(next);
        }
        self.reihenfolge = geordnet;
        Ok(())
    }
    fn entfalte(
        &mut self,
        p: &Project,
        pfad: &[Instanzschritt],
        kante: Option<(usize, &crate::projekt::navigation::Clipansicht)>,
        rate: u32,
    ) -> Result<(), String> {
        let sicht = ebene(p, pfad)?;
        let Some(fenster) = &sicht.globales_fenster else {
            return Ok(());
        };
        let irgendwo_solo = sicht.spuren.iter().any(|t| t.enabled && t.channel.solo);
        // Freie Spurbahnen gehören zur Instanzzeit.
        for lane in p
            .automation
            .iter()
            .filter(|a| a.enabled && !a.points.is_empty())
        {
            let gebunden = p.patterns.iter().any(|m| m.automation_ids.contains(&lane.id))
                || p.clips.iter().any(|c| matches!(&c.content, ClipContent::Automation { automation_id, .. } if automation_id == &lane.id));
            if gebunden || !sicht.spuren.iter().any(|t| t.id == lane.target_id) {
                continue;
            }
            let rhythmisch = lane
                .rhythmus
                .as_ref()
                .is_some_and(|rhythmus| rhythmus.tiefe > 0.0);
            let punkt_limit = if rhythmisch {
                262_144usize.saturating_sub(self.rhythmus_punkte)
            } else {
                usize::MAX
            };
            let punkte = crate::projekt::automation::instanzpunkte(
                lane,
                MusicalTime::ZERO,
                fenster.ende,
                sicht.global_versatz,
                fenster.start,
                fenster.ende,
                punkt_limit,
            )?;
            if rhythmisch {
                self.rhythmus_punkte = self
                    .rhythmus_punkte
                    .checked_add(punkte.len())
                    .filter(|count| *count <= 262_144)
                    .ok_or("Rhythmusautomation ueberschreitet 262144 Stuetzpunkte je Plan")?;
            }
            self.automation.push(ArrangementAutomation {
                track: lane.target_id.clone(),
                effect_id: lane.effect_id.clone(),
                rhythmisch,
                pfad: pfad.to_vec(),
                parameter: lane.parameter.clone(),
                anfang: fenster.start,
                ende: fenster.ende,
                punkte,
            });
        }
        let mut lokale = Vec::new();
        let mut root_audio_spur = 0u16;
        for t in sicht.spuren.iter().filter(|t| {
            matches!(
                &t.content,
                TrackContent::Audio | TrackContent::Instrument { .. }
            )
        }) {
            if self.busse.len() >= MAX_BUSSE {
                return Err("Arrangement überschreitet 256 tatsächliche Instanzkanäle".into());
            }
            let frozen = crate::schnitt::ist_eingefroren(p, &t.id);
            let basis = if frozen {
                ChannelSettings {
                    mute: t.channel.mute,
                    solo: t.channel.solo,
                    ..ChannelSettings::default()
                }
            } else {
                t.channel.clone()
            };
            let edge = if let Some((eltern, clip)) = kante {
                let start = self
                    .uhr
                    .frame_im_kontext(clip.global_start)
                    .map_err(|e| e.to_string())?;
                let ende = self
                    .uhr
                    .frame_im_kontext(clip.global_ende)
                    .map_err(|e| e.to_string())?;
                let laenge = usize::try_from(ende - start).map_err(|_| "Ungültige Gruppenlänge")?;
                let floor =
                    (f64::from(rate) * clip.clip.fades.minimum_ms / 1000.0).round() as usize;
                let start_takt = clip.global_start.quarters() / 4.0;
                let uhr =
                    crate::projekt::schnittuhr::SchnittUhr::neu(p.tempo.0[0].bpm, Some(&p.tempo))?;
                let mut ein = (uhr.spanne(start_takt, clip.clip.fades.fade_in.quarters() / 4.0)?
                    * f64::from(rate))
                .round() as usize;
                let mut aus = (uhr.spanne(
                    clip.global_ende.quarters() / 4.0 - clip.clip.fades.fade_out.quarters() / 4.0,
                    clip.clip.fades.fade_out.quarters() / 4.0,
                )? * f64::from(rate))
                .round() as usize;
                ein = ein.max(floor);
                aus = aus.max(floor);
                let sum = ein.saturating_add(aus);
                if sum > laenge {
                    ein = ((ein as u128 * laenge as u128) / sum as u128) as usize;
                    aus = laenge - ein;
                }
                Some(Kante {
                    eltern,
                    von: self
                        .uhr
                        .frame_im_kontext(fenster.start)
                        .map_err(|e| e.to_string())?,
                    bis: self
                        .uhr
                        .frame_im_kontext(fenster.ende)
                        .map_err(|e| e.to_string())?,
                    start,
                    laenge,
                    ein: super::Kante {
                        art: kurve(&clip.clip.fades.in_curve),
                        n: ein,
                    },
                    aus: super::Kante {
                        art: kurve(&clip.clip.fades.out_curve),
                        n: aus,
                    },
                    gain: 10.0f32.powf(clip.clip.gain_db as f32 / 20.0)
                        * if clip.clip.polarity { -1.0 } else { 1.0 },
                })
            } else {
                None
            };
            let root = if pfad.is_empty() {
                let i = self.roots.len();
                self.roots.push(RootBus {
                    track: t.id.clone(),
                    channel: t.channel.clone(),
                    eingefroren: frozen,
                    enabled: t.enabled,
                    vor_fader: false,
                    spur: if t.deck_id.is_none() && matches!(&t.content, TrackContent::Audio) {
                        let index = root_audio_spur;
                        root_audio_spur = root_audio_spur
                            .checked_add(1)
                            .ok_or("Zu viele Root-Audiospuren")?;
                        Some(index)
                    } else {
                        None
                    },
                });
                Some(i)
            } else {
                None
            };
            let bisher = self
                .busse
                .iter()
                .map(|b| {
                    aktive_fx_anzahl(
                        &b.basis,
                        &self.automation,
                        &b.adresse.track,
                        &b.adresse.pfad,
                    )
                })
                .sum::<usize>();
            let neu = aktive_fx_anzahl(&basis, &self.automation, &t.id, pfad);
            if bisher + neu > 32 {
                return Err(
                    "Arrangement überschreitet 32 aktive Kanal-Effekte; Teilbereiche vorrechnen"
                        .into(),
                );
            }
            let index = self.busse.len();
            lokale.push((t.id.clone(), index));
            let mix_ids = vorbereitete_mix_ids(&basis, &self.automation, &t.id, pfad);
            self.busse.push(Bus {
                adresse: InstrumentBusAdresse {
                    track: t.id.clone(),
                    pfad: pfad.to_vec(),
                },
                kanal: KanonischerKanal::neu_mit_fx_bahnen(
                    &basis,
                    rate,
                    p.tempo.0[0].bpm,
                    &mix_ids,
                )?,
                basis,
                hoerbar: t.enabled && !t.channel.mute && (!irgendwo_solo || t.channel.solo),
                kante: edge,
                root,
                vor_fader: false,
                eingefroren: frozen,
                hand: None,
                fx_automation: Vec::new(),
            });
        }
        for clip in &sicht.clips {
            let ClipContent::Arrangement { repeats, .. } = clip.clip.content else {
                continue;
            };
            if clip.clip.is_frozen_original() || clip.globales_fenster.is_none() {
                continue;
            }
            let parent = lokale
                .iter()
                .find(|(id, _)| id == &clip.clip.track_id)
                .map(|(_, i)| *i)
                .ok_or("Gruppenspur fehlt im Busgraph")?;
            for r in 0..repeats {
                let mut next = pfad.to_vec();
                next.push(Instanzschritt {
                    clip: clip.clip.id.clone(),
                    wiederholung: r,
                });
                self.entfalte(p, &next, Some((parent, clip)), rate)?;
            }
        }
        self.reihenfolge.extend(lokale.into_iter().map(|(_, i)| i));
        Ok(())
    }
    pub(crate) fn pegelbericht(&self) -> PegelBericht {
        let spuren = self
            .busse
            .iter()
            .filter_map(|b| {
                let root = b.root?;
                let spur = self.roots[root].spur?;
                if b.eingefroren {
                    return None;
                }
                let bahnen = self
                    .automation
                    .iter()
                    .filter(|a| {
                        a.track == b.adresse.track
                            && a.pfad.is_empty()
                            && a.parameter == "spurPegel"
                            && !a.punkte.is_empty()
                    })
                    .map(|a| PegelBahnBericht {
                        anfang: a.anfang,
                        ende: a.ende,
                        punkte: a.punkte.clone().into_boxed_slice(),
                    })
                    .collect::<Vec<_>>()
                    .into_boxed_slice();
                if bahnen.is_empty() {
                    return None;
                }
                Some(SpurPegelBericht {
                    spur,
                    hand: b.hand,
                    bahnen,
                })
            })
            .collect::<Vec<_>>()
            .into_boxed_slice();
        PegelBericht {
            spuren,
            uhr: self.uhr.clone(),
            rate: self.rate,
            je_takt: self.je_takt,
        }
    }
    pub(crate) fn anzahl(&self) -> usize {
        self.busse.len()
    }
    pub(crate) fn index(&self, a: &InstrumentBusAdresse) -> Result<usize, String> {
        self.busse
            .iter()
            .position(|b| &b.adresse == a)
            .ok_or_else(|| format!("Instanzbus für Spur {} fehlt", a.track.0))
    }
    /// Dieselbe gerichtete Instanzkante wie schritt; nur Worker-Metadaten.
    pub(crate) fn herkunft_root(&self, mut index: usize) -> Option<usize> {
        for _ in 0..self.busse.len() {
            let b = self.busse.get(index)?;
            if let Some(root) = b.root {
                return Some(root);
            }
            if !b.hoerbar {
                return None;
            }
            let k = b.kante.as_ref()?;
            if k.gain == 0.0 || k.bis <= k.von || k.laenge == 0 {
                return None;
            }
            index = k.eltern;
        }
        None
    }
    pub(crate) fn schritt(
        &mut self,
        frame: u64,
        eingang: &[(f32, f32)],
        aus: &mut [(f32, f32)],
    ) -> Result<(), String> {
        if eingang.len() != self.busse.len() || aus.len() != self.roots.len() {
            return Err("Kanalzahl passt nicht zum vorbereiteten Arrangementgraph".into());
        }
        let hand_frame =
            usize::try_from(frame).map_err(|_| "Handposition überschreitet den Audiobereich")?;
        self.summen.copy_from_slice(eingang);
        self.detektoren.fill((0.0, 0.0));
        aus.fill((0.0, 0.0));
        while let Some(&(at, bpm)) = self.tempo.get(self.tempo_index) {
            if at > frame {
                break;
            }
            for b in &mut self.busse {
                b.kanal.tempo(bpm);
            }
            self.tempo_index += 1;
        }
        // Die Lage im Takt: Ein Sprung oder ein Bereichsexport beginnt mitten im Stück. Einmal am ersten Frame des Laufs,
        // danach hält eine Bewegung im Takt ihre Lage selbst — auch über einen Tempowechsel.
        if self.folgeframe != Some(frame) {
            let hier = self
                .uhr
                .musical_at_seconds(frame as f64 / f64::from(self.rate))
                .map_err(|e| e.to_string())?;
            let schlaege = hier.quarters();
            for b in &mut self.busse {
                b.kanal.schlaglage(schlaege);
            }
        }
        self.folgeframe = frame.checked_add(1);
        let zeit = if self.automation.is_empty() {
            MusicalTime::ZERO
        } else {
            self.uhr
                .musical_at_seconds(frame as f64 / f64::from(self.rate))
                .map_err(|e| e.to_string())?
        };
        for &i in &self.reihenfolge {
            let b = &mut self.busse[i];
            let mut gain = super::db_zu_linear_bounce(b.basis.gain_db as f32);
            let mut pan = b.basis.pan as f32;
            let mut filter = b.basis.filter.position as f32;
            let mut pegel = 1.0f32;
            let mut pegel_fahrt = false;
            // Ein vorab gebundenes Ziel pro Regler: aktive Bahn oder Basiswert.
            // Keine quadratische Suche und kein doppeltes Koeffizientensetzen.
            for ziel in &b.fx_automation {
                let wert = ziel
                    .bahnen
                    .iter()
                    .find_map(|&index| {
                        let lane = &self.automation[index];
                        if zeit >= lane.anfang && zeit < lane.ende {
                            automationswert(&lane.punkte, zeit)
                                .map(|w| if ziel.oktaven { w.exp2() } else { w })
                        } else {
                            None
                        }
                    })
                    .unwrap_or(ziel.basis);
                match ziel.parameter.as_str() {
                    "mix" => {
                        b.kanal.effekt_mix(&ziel.effect_id, wert as f32);
                    }
                    "damping" => {
                        b.kanal.effekt_daempfung(&ziel.effect_id, wert as f32);
                    }
                    parameter => b.kanal.effekt_parameter(&ziel.effect_id, parameter, wert),
                }
            }
            for a in self.automation.iter().filter(|a| {
                a.track == b.adresse.track
                    && a.pfad == b.adresse.pfad
                    && a.effect_id.is_none()
                    && zeit >= a.anfang
                    && zeit < a.ende
            }) {
                let Some(v) = automationswert(&a.punkte, zeit) else {
                    continue;
                };
                match a.parameter.as_str() {
                    "spurPegel" => {
                        pegel *= v as f32;
                        pegel_fahrt = true;
                    }
                    "linearGain" | "linear_gain" | "gain" => gain = v as f32,
                    "gainDb" | "gain_db" => gain = super::db_zu_linear_bounce(v as f32),
                    "pan" => pan = v as f32,
                    "filter" | "filterPosition" | "filter_position" => filter = v as f32,
                    _ => {}
                }
            }
            if pegel_fahrt {
                gain *= super::hand_wirksam(pegel, hand_frame, self.je_takt, b.hand).ist;
            }
            b.kanal.linear_gain(gain);
            b.kanal.balance(pan);
            b.kanal.filterposition(filter);
            let (l, r) = self.summen[i];
            let out = if b.vor_fader {
                b.kanal
                    .schritt_vor_fader_mit_sidechain(l, r, &self.detektoren)
            } else {
                b.kanal.schritt_mit_sidechain(l, r, &self.detektoren)
            };
            self.detektoren[i] = if b.hoerbar { out } else { (0.0, 0.0) };
            if let Some(root) = b.root {
                aus[root] = out;
            } else if b.hoerbar
                && let Some(k) = &b.kante
            {
                let at = frame as i64;
                if at >= k.von
                    && at < k.bis
                    && at >= k.start
                    && at < k.start.saturating_add(k.laenge as i64)
                {
                    let env =
                        super::huellwert((at - k.start) as usize, k.laenge, k.ein, k.aus) * k.gain;
                    self.summen[k.eltern].0 += out.0 * env;
                    self.summen[k.eltern].1 += out.1 * env;
                }
            }
        }
        Ok(())
    }
    pub(crate) fn ruht(&self) -> bool {
        self.busse.iter().all(|b| b.kanal.ruht())
    }
    /// Einmal je Block im Worker (`arrangement::rendere_mit_herkunft`, je 2048 Frames): räumt Denormals aus allen
    /// Kanälen des Graphen.
    pub(crate) fn saeubere(&mut self) {
        for b in &mut self.busse {
            b.kanal.saeubere();
        }
    }
}
fn automationswert(
    punkte: &[crate::projekt::planung::ArrangementPunkt],
    at: MusicalTime,
) -> Option<f64> {
    let first = punkte.first()?;
    let last = punkte.last()?;
    if at <= first.at {
        return Some(first.wert);
    }
    if at >= last.at {
        return Some(last.wert);
    }
    let i = punkte.partition_point(|p| p.at <= at);
    let l = &punkte[i - 1];
    let r = &punkte[i];
    let units = crate::projekt::planung::subtick_einheiten;
    let span = (units(r.at) - units(l.at)) as f64;
    Some(
        l.kurve
            .mische(l.wert, r.wert, (units(at) - units(l.at)) as f64 / span),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::planung::compile_arrangement_pattern_plan;

    #[test]
    fn ueberlappende_reglerbahnen_werden_in_beiden_folgen_abgewiesen() {
        let (p, basis) = handprojekt();
        for parameter in ["gain", "gainDb", "pan", "filter", "mix", "damping"] {
            let mut a = basis.clone();
            a.parameter = parameter.into();
            let mut b = a.clone();
            b.punkte[0].wert = 0.9;
            for bahnen in [vec![a.clone(), b.clone()], vec![b, a]] {
                assert!(
                    eindeutige_automation(&bahnen)
                        .unwrap_err()
                        .contains("Mehrdeutige")
                );
                if parameter != "mix" && parameter != "damping" {
                    assert!(Gruppenbus::neu(&p, 48_000, bahnen, &[]).is_err());
                }
            }
        }
    }

    #[test]
    fn aliasnamen_gehoeren_zum_selben_regler() {
        let (_, basis) = handprojekt();
        for namen in [
            &["gain", "linearGain", "linear_gain", "gainDb", "gain_db"][..],
            &["filter", "filterPosition", "filter_position"][..],
        ] {
            for links in namen {
                for rechts in namen {
                    let mut a = basis.clone();
                    a.parameter = (*links).into();
                    let mut b = a.clone();
                    b.parameter = (*rechts).into();
                    assert!(eindeutige_automation(&[a, b]).is_err());
                }
            }
        }
    }

    #[test]
    fn fenster_instanz_spur_und_effekt_trennen_schreiber() {
        let (_, mut a) = handprojekt();
        a.parameter = "pan".into();
        for fall in 0..6 {
            let mut b = a.clone();
            match fall {
                0 => b.anfang = a.ende,
                1 => b.track = ObjectId("andere-spur".into()),
                2 => b.pfad.push(Instanzschritt {
                    clip: ObjectId("andere-instanz".into()),
                    wiederholung: 0,
                }),
                3 => b.effect_id = Some(ObjectId("anderer-effekt".into())),
                4 => b.parameter = "filter".into(),
                _ => b.punkte.clear(),
            }
            for bahnen in [vec![a.clone(), b.clone()], vec![b, a.clone()]] {
                eindeutige_automation(&bahnen).unwrap();
            }
        }
        let mut b = a.clone();
        b.anfang = MusicalTime {
            tick: a.ende.tick - 1,
            sub_tick: u32::MAX,
        };
        assert!(
            eindeutige_automation(&[a, b]).is_err(),
            "ein Subtick Ueberlappung zaehlt"
        );
    }

    #[test]
    fn freie_doppelte_bahnen_sind_gueltige_dokumente_aber_keine_eindeutigen_plaene() {
        let (mut p, basis) = handprojekt();
        for index in 0..2 {
            p.automation.push(crate::projekt::AutomationLane {
                id: ObjectId(format!("probe:lane:{index}")),
                target_id: basis.track.clone(),
                effect_id: None,
                parameter: if index == 0 { "gain" } else { "gainDb" }.into(),
                enabled: true,
                mode: crate::projekt::AutomationMode::Read,
                points: vec![crate::projekt::AutomationPoint {
                    id: ObjectId(format!("probe:point:{index}")),
                    at: MusicalTime::ZERO,
                    value: 0.5,
                    curve: "linear".into(),
                }],
                rhythmus: None,
            });
        }
        p.validate().unwrap();
        for _ in 0..2 {
            assert!(Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).is_err());
            p.automation.reverse();
        }
        p.automation[0].enabled = false;
        assert!(Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).is_ok());
    }

    #[test]
    fn zwei_ueberlagerte_automationsclips_konkurrieren_im_selben_bus() {
        let (mut p, basis) = handprojekt();
        let mut track = p
            .tracks
            .iter()
            .find(|t| t.id == basis.track)
            .unwrap()
            .clone();
        track.id = ObjectId("probe:automation-track".into());
        track.content = TrackContent::Automation;
        let track_id = track.id.clone();
        p.arrangements[0].track_ids.push(track_id.clone());
        p.tracks.push(track);
        let lane_id = ObjectId("probe:clip-lane".into());
        p.automation.push(crate::projekt::AutomationLane {
            id: lane_id.clone(),
            target_id: basis.track,
            effect_id: None,
            parameter: "filter".into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: ObjectId("probe:clip-point".into()),
                at: MusicalTime::ZERO,
                value: 0.5,
                curve: "linear".into(),
            }],
            rhythmus: None,
        });
        let vorlage = projekt()
            .clips
            .into_iter()
            .find(|c| matches!(&c.content, ClipContent::Audio { .. }))
            .unwrap();
        for index in 0..2 {
            let mut clip = vorlage.clone();
            clip.id = ObjectId(format!("probe:automation-clip:{index}"));
            clip.arrangement_id = p.root_arrangement_id.clone();
            clip.track_id = track_id.clone();
            clip.start = MusicalTime::ZERO;
            clip.duration = MusicalTime::ticks(1920);
            clip.processing.clear();
            clip.content = ClipContent::Automation {
                automation_id: lane_id.clone(),
                offset: MusicalTime::ZERO,
            };
            p.clips.push(clip);
        }
        p.validate().unwrap();
        let plan = compile_arrangement_pattern_plan(&p, 48_000).unwrap();
        assert_eq!(plan.arrangement_automation.len(), 2);
        let mut bahnen = plan.arrangement_automation;
        assert!(Gruppenbus::neu(&p, 48_000, bahnen.clone(), &[]).is_err());
        bahnen.reverse();
        assert!(Gruppenbus::neu(&p, 48_000, bahnen, &[]).is_err());
    }

    #[test]
    fn spurpegel_multipliziert_weiter_und_bericht_folgt_dem_pcm() {
        let (p, a) = handprojekt();
        let mut b = a.clone();
        for punkt in &mut b.punkte {
            punkt.wert = 0.5;
        }
        let mut vor = Gruppenbus::neu(&p, 48_000, vec![a.clone(), b.clone()], &[]).unwrap();
        let mut rueck = Gruppenbus::neu(&p, 48_000, vec![b, a], &[]).unwrap();
        let bericht = vor.pegelbericht();
        let mut aus_v = [(0.0, 0.0)];
        let mut aus_r = aus_v;
        for frame in [0, 12_000, 24_000, 48_000] {
            vor.schritt(frame, &[(0.4, -0.2)], &mut aus_v).unwrap();
            rueck.schritt(frame, &[(0.4, -0.2)], &mut aus_r).unwrap();
            assert_eq!(aus_v, aus_r);
            let (_, wert) = bericht.werte(frame).next().unwrap();
            assert!((aus_v[0].0 - 0.4 * wert.ist).abs() < 1e-6);
            assert!((aus_v[0].1 + 0.2 * wert.ist).abs() < 1e-6);
        }
    }

    fn test_fx(id: &str, kind: crate::projekt::EffectKind, mix: f64) -> crate::projekt::Effect {
        crate::projekt::Effect {
            id: ObjectId(id.into()),
            kind,
            enabled: true,
            bypassed: false,
            mix,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: crate::projekt::Parameters::new(),
        }
    }

    fn fx_budget_projekt(aktive: usize) -> Project {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            "fx-budget",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        let vorlage = p.tracks[0].clone();
        for index in 0..aktive {
            let mut track = vorlage.clone();
            track.id = ObjectId(format!("track:fx-budget-{index}"));
            track.name = format!("FX {index}");
            track.channel.effect_send = 0.8;
            let effect_id = ObjectId(format!("fx:budget-{index}"));
            track.channel.effects = vec![test_fx(
                &effect_id.0,
                crate::projekt::EffectKind::Echo,
                if index == aktive - 1 { 0.0 } else { 0.5 },
            )];
            let track_id = track.id.clone();
            p.arrangements[0].track_ids.push(track_id.clone());
            p.tracks.push(track);
            if index == aktive - 1 {
                p.automation.push(crate::projekt::AutomationLane {
                    id: ObjectId("automation:fx-budget-zero-mix".into()),
                    target_id: track_id,
                    effect_id: Some(effect_id),
                    parameter: "mix".into(),
                    enabled: true,
                    mode: crate::projekt::AutomationMode::Read,
                    points: vec![crate::projekt::AutomationPoint {
                        id: ObjectId("automation:fx-budget-zero-mix:p0".into()),
                        at: MusicalTime::ZERO,
                        value: 0.75,
                        curve: "linear".into(),
                    }],
                    rhythmus: None,
                });
            }
        }
        if aktive > 0 {
            let track = p.tracks.last_mut().unwrap();
            // Je ein ausgeschalteter und ein umgangener Effekt mit positiver Mixbahn: Beide dürfen nicht zählen.
            for (suffix, disabled, bypassed) in
                [("disabled", true, false), ("bypassed", false, true)]
            {
                let mut effect = test_fx(
                    &format!("fx:budget-{suffix}"),
                    crate::projekt::EffectKind::Hall,
                    0.5,
                );
                effect.enabled = !disabled;
                effect.bypassed = bypassed;
                let effect_id = effect.id.clone();
                track.channel.effects.push(effect);
                p.automation.push(crate::projekt::AutomationLane {
                    id: ObjectId(format!("automation:fx-budget-{suffix}")),
                    target_id: track.id.clone(),
                    effect_id: Some(effect_id),
                    parameter: "mix".into(),
                    enabled: true,
                    mode: crate::projekt::AutomationMode::Read,
                    points: vec![crate::projekt::AutomationPoint {
                        id: ObjectId(format!("automation:fx-budget-{suffix}:p0")),
                        at: MusicalTime::ZERO,
                        value: 0.9,
                        curve: "linear".into(),
                    }],
                    rhythmus: None,
                });
            }
        }
        p
    }

    fn vollsignal_fx_budget_projekt(aktive: usize) -> Project {
        let mut p = fx_budget_projekt(aktive);
        for track in &mut p.tracks {
            track.channel.effect_send = 0.0;
            for effect in &mut track.channel.effects {
                effect.kind = crate::projekt::EffectKind::Saturation;
                effect.parameters = [("driveDb".into(), serde_json::json!(12.0))]
                    .into_iter()
                    .collect();
            }
        }
        p
    }

    #[test]
    fn fx_mixautomation_bleibt_bei_umordnung_an_der_effekt_id_und_aktiviert_nullmix() {
        for umgekehrt in [false, true] {
            let mut p = crate::projekt::migration::migrate(
                &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
                "fx-lane-bus",
            )
            .unwrap();
            p.arrangements[0].length = MusicalTime::ticks(3840);
            let track = p.arrangements[0].track_ids[0].clone();
            let fx_a = test_fx("fx:a", crate::projekt::EffectKind::Echo, 0.25);
            let fx_b = test_fx("fx:b", crate::projekt::EffectKind::Hall, 0.0);
            p.tracks
                .iter_mut()
                .find(|t| t.id == track)
                .unwrap()
                .channel
                .effects = if umgekehrt {
                vec![fx_b.clone(), fx_a.clone()]
            } else {
                vec![fx_a.clone(), fx_b.clone()]
            };
            let lane = ArrangementAutomation {
                track: track.clone(),
                effect_id: Some(fx_b.id.clone()),
                rhythmisch: false,
                pfad: Vec::new(),
                parameter: "mix".into(),
                anfang: MusicalTime::ZERO,
                ende: MusicalTime::ticks(3840),
                punkte: vec![crate::projekt::planung::ArrangementPunkt {
                    at: MusicalTime::ZERO,
                    wert: 0.8,
                    kurve: crate::projekt::automation::Kurve::Linear,
                }],
            };
            let mut g = Gruppenbus::neu(&p, 48_000, vec![lane], &[]).unwrap();
            let mut roots = vec![(0.0, 0.0)];
            g.schritt(0, &[(0.0, 0.0)], &mut roots).unwrap();
            let kanal = &g.busse[0].kanal;
            assert_eq!(
                kanal.test_effekt_anzahl(),
                2,
                "Nullmix mit positiver Bahn bekommt DSP"
            );
            assert_eq!(kanal.test_effekt_send(&fx_a.id), Some(0.25));
            assert_eq!(kanal.test_effekt_send(&fx_b.id), Some(0.8));
        }
    }

    #[test]
    fn fx_budget_zaehlt_32_busse_mit_nullmixbahn_und_ignoriert_fremde_oder_inaktive_effekte() {
        let p = fx_budget_projekt(32);
        p.validate().unwrap();
        let mut g = Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).unwrap();
        assert_eq!(
            g.busse
                .iter()
                .map(|bus| bus.kanal.test_effekt_anzahl())
                .sum::<usize>(),
            32,
            "32 tatsaechlich aktive Bus-FX inklusive Nullmix-Bahn muessen gebaut werden"
        );
        let zero_mix_id = ObjectId("fx:budget-31".into());
        // Der Bau setzt den Send aus dem Projektwert (Mix 0, also 0); die Bahn wirkt erst im Schritt.
        assert_eq!(
            g.busse
                .iter()
                .find_map(|bus| bus.kanal.test_effekt_send(&zero_mix_id)),
            Some(0.0)
        );
        let eingang = vec![(0.0, 0.0); g.anzahl()];
        let mut aus = vec![(0.0, 0.0); g.roots.len()];
        g.schritt(0, &eingang, &mut aus).unwrap();
        assert_eq!(
            g.busse
                .iter()
                .find_map(|bus| bus.kanal.test_effekt_send(&zero_mix_id)),
            Some(0.75 * 0.8)
        );
        let last_bus = g
            .busse
            .iter()
            .find(|bus| bus.adresse.track.0 == "track:fx-budget-31")
            .unwrap();
        assert_eq!(
            last_bus.kanal.test_effekt_anzahl(),
            1,
            "bypass/deaktiviert bleibt DSP-frei"
        );

        let fx_id = ObjectId("fx:gleiche-id".into());
        let channel = ChannelSettings {
            effect_send: 1.0,
            effects: vec![test_fx(&fx_id.0, crate::projekt::EffectKind::Echo, 0.0)],
            ..ChannelSettings::default()
        };
        let fremde_bahn = ArrangementAutomation {
            track: ObjectId("track:fremd".into()),
            effect_id: Some(fx_id),
            rhythmisch: false,
            pfad: Vec::new(),
            parameter: "mix".into(),
            anfang: MusicalTime::ZERO,
            ende: MusicalTime::ticks(3840),
            punkte: vec![crate::projekt::planung::ArrangementPunkt {
                at: MusicalTime::ZERO,
                wert: 0.9,
                kurve: crate::projekt::automation::Kurve::Linear,
            }],
        };
        assert_eq!(
            aktive_fx_anzahl(
                &channel,
                &[fremde_bahn],
                &ObjectId("track:besitzer".into()),
                &[]
            ),
            0,
            "gleiche Effect-ID an einer fremden Spur aktiviert keinen Effekt"
        );
    }

    #[test]
    fn fx_budget_lehnt_33_instanz_vor_dem_effekt_dsp_bau_ab() {
        let p = fx_budget_projekt(33);
        p.validate().unwrap();
        let mut automation = Vec::new();
        let mut rhythmus_punkte = 0;
        let mut instanzen = 0;
        let fehler = fx_budget_vorab(
            &p,
            &[],
            &mut automation,
            &mut rhythmus_punkte,
            &mut instanzen,
        )
        .unwrap_err();
        assert!(fehler.contains("32 aktive Kanal-Effekte"));
        assert!(
            crate::schnitt::arrangement::aktive_effekte_pruefen(&p)
                .unwrap_err()
                .contains("32 aktive Kanal-Effekte"),
            "die Vorpruefung vor dem Decoder muss dieselbe 33. aktive FX ablehnen"
        );
        let plan = compile_arrangement_pattern_plan(&p, 48_000).unwrap();
        assert!(
            crate::schnitt::arrangement::arbeitsbedarf(&p, &plan, false)
                .unwrap_err()
                .contains("32 aktive Kanal-Effekte"),
            "der Brokerbedarf muss vor DSP-/PCM-Bau dieselbe 33. aktive FX ablehnen"
        );
        assert!(
            Gruppenbus::neu(&p, 48_000, Vec::new(), &[])
                .err()
                .expect("33 aktive FX muessen abgelehnt werden")
                .contains("32 aktive Kanal-Effekte")
        );
    }

    #[test]
    fn vollsignal_insert_budget_zaehlt_32_ohne_send_und_lehnt_33_vorab_ab() {
        let genau32 = vollsignal_fx_budget_projekt(32);
        genau32.validate().unwrap();
        let plan32 = compile_arrangement_pattern_plan(&genau32, 48_000).unwrap();
        assert_eq!(effekt_budget_vorab(&genau32, &[]).unwrap(), 32);
        assert_eq!(
            crate::schnitt::arrangement::arbeitsbedarf(&genau32, &plan32, false).unwrap(),
            crate::schnitt::arrangement::arbeitsbedarf(
                &fx_budget_projekt(32),
                &compile_arrangement_pattern_plan(&fx_budget_projekt(32), 48_000).unwrap(),
                false
            )
            .unwrap(),
            "Vollsignal-Inserts brauchen denselben DSP-Puffer wie aktive Send-Effekte"
        );
        let bus32 = Gruppenbus::neu(&genau32, 48_000, Vec::new(), &[]).unwrap();
        assert_eq!(
            bus32
                .busse
                .iter()
                .map(|bus| bus.kanal.test_effekt_anzahl())
                .sum::<usize>(),
            32
        );

        let genau33 = vollsignal_fx_budget_projekt(33);
        genau33.validate().unwrap();
        assert!(
            effekt_budget_vorab(&genau33, &[])
                .unwrap_err()
                .contains("32 aktive Kanal-Effekte")
        );
        let plan33 = compile_arrangement_pattern_plan(&genau33, 48_000).unwrap();
        assert!(
            crate::schnitt::arrangement::arbeitsbedarf(&genau33, &plan33, false)
                .unwrap_err()
                .contains("32 aktive Kanal-Effekte")
        );
        assert!(
            Gruppenbus::neu(&genau33, 48_000, Vec::new(), &[])
                .err()
                .expect("33 aktive Inserts muessen vor DSP-Bau abgelehnt werden")
                .contains("32 aktive Kanal-Effekte")
        );
    }

    #[test]
    fn arrangement_brokerbudget_zaehlt_positive_mixbahn_und_rhythmus_bei_nullbasis() {
        let projekt = fx_budget_projekt(1);
        projekt.validate().unwrap();
        let plan = compile_arrangement_pattern_plan(&projekt, 48_000).unwrap();
        let mit_mixbahn = crate::schnitt::arrangement::arbeitsbedarf(&projekt, &plan, false)
            .expect("positive Mixbahn aktiviert den Effekt");
        assert_eq!(effekt_budget_vorab(&projekt, &[]).unwrap(), 1);

        let mut ohne_mixbahn = projekt.clone();
        ohne_mixbahn.automation.clear();
        ohne_mixbahn
            .tracks
            .iter_mut()
            .find(|track| track.id.0 == "track:fx-budget-0")
            .unwrap()
            .channel
            .effects[0]
            .mix = 0.5;
        let plan_statisch = compile_arrangement_pattern_plan(&ohne_mixbahn, 48_000).unwrap();
        let statisch =
            crate::schnitt::arrangement::arbeitsbedarf(&ohne_mixbahn, &plan_statisch, false)
                .expect("statischer Effekt wird budgetiert");
        assert_eq!(mit_mixbahn, statisch, "Mixbahn braucht denselben FX-Puffer");

        let mut rhythmisch = projekt;
        rhythmisch.automation[0].points[0].value = 0.0;
        rhythmisch.automation[0].rhythmus = Some(crate::projekt::AutomationRhythmus {
            periode: MusicalTime::ticks(480),
            tiefe: 0.75,
            phase: 0.0,
            form: crate::projekt::AutomationRhythmusForm::Sinus,
        });
        rhythmisch.validate().unwrap();
        assert_eq!(effekt_budget_vorab(&rhythmisch, &[]).unwrap(), 1);
        let plan_rhythmisch = compile_arrangement_pattern_plan(&rhythmisch, 48_000).unwrap();
        let mit_rhythmus =
            crate::schnitt::arrangement::arbeitsbedarf(&rhythmisch, &plan_rhythmisch, false)
                .expect("Rhythmus mit positiver Tiefe aktiviert den Effekt bei Nullbasis");
        let mut rhythmisch_statisch = rhythmisch.clone();
        rhythmisch_statisch
            .tracks
            .iter_mut()
            .find(|track| track.id.0 == "track:fx-budget-0")
            .unwrap()
            .channel
            .effects[0]
            .mix = 0.5;
        let plan_rhythmisch_statisch =
            compile_arrangement_pattern_plan(&rhythmisch_statisch, 48_000).unwrap();
        let statisch_mit_rhythmus = crate::schnitt::arrangement::arbeitsbedarf(
            &rhythmisch_statisch,
            &plan_rhythmisch_statisch,
            false,
        )
        .expect("statischer Effekt mit derselben Rhythmusbahn");
        assert_eq!(
            mit_rhythmus, statisch_mit_rhythmus,
            "positive rhythmische Mixbahn bei Nullbasis braucht denselben FX-Puffer"
        );
    }

    #[test]
    fn fx_automation_stellt_mix_nach_bahnende_und_luecke_auf_basiswert_zurueck() {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            "fx-lane-reset",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        let track = p.arrangements[0].track_ids[0].clone();
        let mut effect = test_fx("fx:reset", crate::projekt::EffectKind::Echo, 0.2);
        effect.damping = 0.15;
        p.tracks
            .iter_mut()
            .find(|t| t.id == track)
            .unwrap()
            .channel
            .effects = vec![effect.clone()];
        let lane = ArrangementAutomation {
            track,
            effect_id: Some(effect.id.clone()),
            rhythmisch: false,
            pfad: Vec::new(),
            parameter: "mix".into(),
            anfang: MusicalTime::ticks(960),
            ende: MusicalTime::ticks(1920),
            punkte: vec![crate::projekt::planung::ArrangementPunkt {
                at: MusicalTime::ticks(960),
                wert: 0.8,
                kurve: crate::projekt::automation::Kurve::Linear,
            }],
        };
        let mut g = Gruppenbus::neu(&p, 48_000, vec![lane], &[]).unwrap();
        let mut roots = vec![(0.0, 0.0)];
        // Bei 120 BPM entsprechen 24.000 Frames einem Viertel bzw. 960 Ticks.
        g.schritt(0, &[(0.0, 0.0)], &mut roots).unwrap();
        assert_eq!(g.busse[0].kanal.test_effekt_send(&effect.id), Some(0.2));
        g.schritt(24_000, &[(0.0, 0.0)], &mut roots).unwrap();
        assert_eq!(g.busse[0].kanal.test_effekt_send(&effect.id), Some(0.8));
        // Nach dem Ende darf der zuletzt gesetzte Wert nicht bis Renderende
        // kleben.
        g.schritt(48_000, &[(0.0, 0.0)], &mut roots).unwrap();
        assert_eq!(g.busse[0].kanal.test_effekt_send(&effect.id), Some(0.2));
    }

    #[test]
    fn fx_daempfungsautomation_stellt_nach_bahnende_den_statischen_dsp_wert_wieder_her() {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            "fx-damping-reset",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        let track = p.arrangements[0].track_ids[0].clone();
        let mut effect = test_fx("fx:damping-reset", crate::projekt::EffectKind::Echo, 0.8);
        effect.damping = 0.15;
        p.tracks
            .iter_mut()
            .find(|t| t.id == track)
            .unwrap()
            .channel
            .effects = vec![effect.clone()];
        let lane = ArrangementAutomation {
            track,
            effect_id: Some(effect.id),
            rhythmisch: false,
            pfad: Vec::new(),
            parameter: "damping".into(),
            anfang: MusicalTime::ZERO,
            ende: MusicalTime::ticks(960),
            punkte: vec![crate::projekt::planung::ArrangementPunkt {
                at: MusicalTime::ZERO,
                wert: 0.95,
                kurve: crate::projekt::automation::Kurve::Linear,
            }],
        };
        let mut automatisiert = Gruppenbus::neu(&p, 48_000, vec![lane], &[]).unwrap();
        let mut statisch = Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).unwrap();
        let mut out_a = vec![(0.0, 0.0)];
        let mut out_s = vec![(0.0, 0.0)];
        for frame in 0..96_100u64 {
            // Die Bahn laeuft bei Stille aus. Der Impuls kommt erst nach ihrem
            // Ende: Beide DSPs muessen danach wieder denselben Basiswert nutzen.
            let input = if frame == 24_001 {
                (1.0, 0.0)
            } else {
                (0.0, 0.0)
            };
            automatisiert.schritt(frame, &[input], &mut out_a).unwrap();
            statisch.schritt(frame, &[input], &mut out_s).unwrap();
            if frame >= 24_001 {
                assert_eq!(
                    out_a[0].0.to_bits(),
                    out_s[0].0.to_bits(),
                    "links bei Frame {frame}"
                );
                assert_eq!(
                    out_a[0].1.to_bits(),
                    out_s[0].1.to_bits(),
                    "rechts bei Frame {frame}"
                );
            }
        }
    }

    /// Eine Root-Audiospur mit genau einem Filter-Insert (Mix 0, kein Send) — für die Tests.
    fn filter_insert_projekt(name: &str, mode: &str, cutoff_hz: f64) -> (Project, ObjectId) {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            name,
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        let track = p.arrangements[0].track_ids[0].clone();
        let mut effect = test_fx(
            &format!("fx:{name}"),
            crate::projekt::EffectKind::Filter,
            0.0,
        );
        effect.parameters = [
            ("mode".into(), serde_json::json!(mode)),
            ("cutoffHz".into(), serde_json::json!(cutoff_hz)),
            (
                "resonanceQ".into(),
                serde_json::json!(std::f64::consts::FRAC_1_SQRT_2),
            ),
        ]
        .into_iter()
        .collect();
        p.tracks.iter_mut().find(|t| t.id == track).unwrap().channel = ChannelSettings {
            effect_send: 0.0,
            effects: vec![effect],
            ..ChannelSettings::default()
        };
        p.validate().unwrap();
        (p, track)
    }

    /// Eine Rechteckbahn auf dem Mix eines Filter-Inserts springt nicht, gefahren durch den Gruppenbus — der
    /// setzt je Abtastwert erst den Projektwert (0) und dann den Bahnwert, und zählen darf nur das Ziel beim
    /// Schritt. Ein Hochpass auf Gleichspannung 0,5 gibt trocken 0,5 und bearbeitet fast 0. Mit Glätter bleibt jeder
    /// Schritt unter 0,01, und wo er steht, ist Mix 0 Bit für Bit trocken.
    #[test]
    fn rechteckbahn_auf_dem_insertmix_springt_nicht() {
        let (p, track) = filter_insert_projekt("rechteck", "highpass", 1_000.0);
        let punkt = |at: MusicalTime, wert: f64| crate::projekt::planung::ArrangementPunkt {
            at,
            wert,
            kurve: crate::projekt::automation::Kurve::Gehalten,
        };
        let bahn = ArrangementAutomation {
            track: track.clone(),
            effect_id: Some(ObjectId("fx:rechteck".into())),
            rhythmisch: false,
            pfad: Vec::new(),
            parameter: "mix".into(),
            anfang: MusicalTime::ZERO,
            ende: MusicalTime::ticks(3840),
            punkte: vec![
                punkt(MusicalTime::ZERO, 0.0),
                punkt(MusicalTime::ticks(960), 1.0),
                punkt(MusicalTime::ticks(1920), 0.0),
            ],
        };
        let mut g = Gruppenbus::neu(&p, 48_000, vec![bahn], &[]).unwrap();
        let bus = g
            .index(&InstrumentBusAdresse {
                track,
                pfad: Vec::new(),
            })
            .unwrap();
        assert_eq!(
            g.busse[bus].kanal.test_effekt_anzahl(),
            1,
            "Mix 0 mit positiver Bahn bekommt DSP"
        );
        let mut eingang = vec![(0.0, 0.0); g.anzahl()];
        let mut aus = vec![(0.0, 0.0); g.roots.len()];
        let mut groesster_schritt = 0.0f32;
        let mut vorher = 0.5f32;
        let mut nass_max = 0.0f32;
        for frame in 0..72_000u64 {
            eingang[bus] = (0.5, 0.5);
            g.schritt(frame, &eingang, &mut aus).unwrap();
            let y = aus[0].0;
            groesster_schritt = groesster_schritt.max((y - vorher).abs());
            vorher = y;
            if !(23_000..60_000).contains(&frame) {
                assert_eq!(
                    y.to_bits(),
                    0.5f32.to_bits(),
                    "Mix 0 ist trocken (Frame {frame})"
                );
            }
            if (36_000..47_000).contains(&frame) {
                nass_max = nass_max.max(y.abs());
            }
        }
        assert!(
            nass_max < 0.01,
            "Kontrolle: Mitten in der Bahn klingt nur der Hochpass ({nass_max}), trocken und nass liegen 0,5 auseinander"
        );
        assert!(
            groesster_schritt < 0.01,
            "grösster Schritt {groesster_schritt}: der Mix springt"
        );
    }

    /// `Gruppenbus::saeubere` erreicht die Kanäle des Graphen: Ein 20-Hz-Tiefpass als Insert klingt nach einem
    /// Impuls 200 000 Abtastwerte lang aus.
    #[test]
    fn saeubern_erreicht_die_kanaele_des_graphen() {
        let (mut p, track) = filter_insert_projekt("saeubern", "lowpass", 20.0);
        p.tracks
            .iter_mut()
            .find(|t| t.id == track)
            .unwrap()
            .channel
            .effects[0]
            .mix = 1.0;
        p.validate().unwrap();
        let mut g = Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).unwrap();
        let bus = g
            .index(&InstrumentBusAdresse {
                track,
                pfad: Vec::new(),
            })
            .unwrap();
        let mut eingang = vec![(0.0, 0.0); g.anzahl()];
        let mut aus = vec![(0.0, 0.0); g.roots.len()];
        for frame in 0..=200_000u64 {
            eingang[bus] = if frame == 0 { (1.0, -1.0) } else { (0.0, 0.0) };
            g.schritt(frame, &eingang, &mut aus).unwrap();
        }
        assert!(
            g.busse[bus].kanal.test_insert_zustand_subnormal(),
            "Kontrolle: vor dem Säubern steht der Insert subnormal"
        );
        g.saeubere();
        assert!(
            g.busse
                .iter()
                .all(|b| !b.kanal.test_insert_zustand_subnormal()),
            "nach dem Säubern ist kein Insert-Zustand subnormal"
        );
    }

    fn projekt_c() -> (Project, ObjectId, ObjectId) {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{},{}],"clips":[]}),
            "folgen",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        let target = p.arrangements[0].track_ids[0].clone();
        let source = p.arrangements[0].track_ids[1].clone();
        let mut effect = test_fx("fx:lv4", crate::projekt::EffectKind::Compressor, 1.0);
        effect.parameters = crate::projekt::effekt_parameter::default_effekt_parameter(effect.kind);
        effect
            .parameters
            .insert("sidechainTrackId".into(), serde_json::json!(source));
        effect
            .parameters
            .insert("thresholdDbfs".into(), serde_json::json!(-20.0));
        effect
            .parameters
            .insert("ratio".into(), serde_json::json!(8.0));
        effect
            .parameters
            .insert("attackMs".into(), serde_json::json!(0.1));
        effect
            .parameters
            .insert("releaseMs".into(), serde_json::json!(1.0));
        p.tracks
            .iter_mut()
            .find(|t| t.id == target)
            .unwrap()
            .channel
            .effects
            .push(effect);
        (p, target, source)
    }

    #[test]
    fn sidechain_duckt_im_selben_frame_unabhaengig_von_der_spurfolge() {
        for rate in [44_100, 48_000, 96_000] {
            let (p, target, source) = projekt_c();
            // Derselbe native Stand nach Speichern/Lesen.
            let p: Project = serde_json::from_slice(&serde_json::to_vec(&p).unwrap()).unwrap();
            let mut g = Gruppenbus::neu(&p, rate, Vec::new(), &[]).unwrap();
            let ti = g
                .index(&InstrumentBusAdresse {
                    track: target.clone(),
                    pfad: vec![],
                })
                .unwrap();
            let si = g
                .index(&InstrumentBusAdresse {
                    track: source.clone(),
                    pfad: vec![],
                })
                .unwrap();
            assert!(
                g.reihenfolge.iter().position(|&i| i == si)
                    < g.reihenfolge.iter().position(|&i| i == ti)
            );
            assert!(!g.busse[si].vor_fader, "Detektor muss den Fader enthalten");
            let root = g.roots.iter().position(|r| r.track == target).unwrap();
            let mut input = vec![(0.0, 0.0); g.anzahl()];
            let mut out = vec![(0.0, 0.0); g.roots.len()];
            input[ti] = (0.1, -0.05);
            g.schritt(0, &input, &mut out).unwrap();
            assert_eq!(
                out[root],
                (0.1, -0.05),
                "externe Stille darf das Ziel nicht selbst detektieren"
            );
            input[si] = (1.0, 0.0);
            g.schritt(1, &input, &mut out).unwrap();
            assert!(out[root].0 < 0.1, "kein Frame Verzoegerung bei {rate}");
            for frame in 2..rate / 10 {
                g.schritt(u64::from(frame), &input, &mut out).unwrap();
            }
            assert!(out[root].0 < 0.025);
            assert!((out[root].1 / out[root].0 + 0.5).abs() < 1e-6);
            assert_eq!(
                out[g.roots.iter().position(|r| r.track == source).unwrap()],
                (1.0, 0.0)
            );
            input[si] = (0.0, 0.0);
            for frame in rate / 10..rate / 5 {
                g.schritt(u64::from(frame), &input, &mut out).unwrap();
            }
            assert!((out[root].0 - 0.1).abs() < 1e-6, "Release muss freigeben");
        }
    }

    #[test]
    fn sidechain_achtet_fader_mute_solo_und_mehrere_kompressoren() {
        for fall in 0..5 {
            let (mut p, target, source) = projekt_c();
            match fall {
                0 => {
                    p.tracks
                        .iter_mut()
                        .find(|t| t.id == source)
                        .unwrap()
                        .channel
                        .gain_db = -60.0
                }
                1 => {
                    p.tracks
                        .iter_mut()
                        .find(|t| t.id == source)
                        .unwrap()
                        .channel
                        .mute = true
                }
                2 => {
                    p.tracks
                        .iter_mut()
                        .find(|t| t.id == target)
                        .unwrap()
                        .channel
                        .solo = true
                }
                3 => {
                    p.tracks
                        .iter_mut()
                        .find(|t| t.id == source)
                        .unwrap()
                        .enabled = false
                }
                _ => {
                    let track = p.tracks.iter_mut().find(|t| t.id == target).unwrap();
                    let mut second = track.channel.effects[0].clone();
                    second.id = ObjectId("fx:zweiter".into());
                    track.channel.effects.push(second);
                }
            }
            let mut g = Gruppenbus::neu(&p, 48_000, vec![], &[]).unwrap();
            let mut input = vec![(0.0, 0.0); g.anzahl()];
            input[g
                .index(&InstrumentBusAdresse {
                    track: source,
                    pfad: vec![],
                })
                .unwrap()] = (1.0, 1.0);
            input[g
                .index(&InstrumentBusAdresse {
                    track: target.clone(),
                    pfad: vec![],
                })
                .unwrap()] = (0.1, 0.1);
            let mut out = vec![(0.0, 0.0); g.roots.len()];
            for frame in 0..1000 {
                g.schritt(frame, &input, &mut out).unwrap();
            }
            let result = out[g.roots.iter().position(|r| r.track == target).unwrap()].0;
            if fall < 4 {
                assert_eq!(result, 0.1, "Fall {fall}");
            } else {
                assert!(result < 0.005, "zwei Kompressoren nutzen denselben Key");
            }
        }
    }

    #[test]
    fn alle_klangbahnen_wirken_und_geben_den_basiswert_nach_dem_fenster_frei() {
        use crate::projekt::EffectKind;
        for (kind, parameter, wert) in [
            (EffectKind::Filter, "cutoffHz", 5_000.0),
            (EffectKind::Filter, "resonanceQ", 3.0),
            (EffectKind::Saturation, "driveDb", 18.0),
            (EffectKind::Compressor, "thresholdDbfs", -40.0),
            (EffectKind::Compressor, "ratio", 16.0),
            (EffectKind::Compressor, "attackMs", 0.1),
            (EffectKind::Compressor, "releaseMs", 2_000.0),
            (EffectKind::Compressor, "kneeDb", 24.0),
            (EffectKind::Compressor, "makeupDb", 6.0),
        ] {
            let (mut p, target, _) = projekt_c();
            let effect = &mut p
                .tracks
                .iter_mut()
                .find(|t| t.id == target)
                .unwrap()
                .channel
                .effects[0];
            effect.kind = kind;
            effect.parameters = crate::projekt::effekt_parameter::default_effekt_parameter(kind);
            let id = effect.id.clone();
            let basis = effect.parameters[parameter].as_f64().unwrap();
            let bahn = ArrangementAutomation {
                track: target.clone(),
                effect_id: Some(id.clone()),
                rhythmisch: false,
                pfad: vec![],
                parameter: parameter.into(),
                anfang: MusicalTime::ZERO,
                ende: MusicalTime::ticks(960),
                punkte: vec![crate::projekt::planung::ArrangementPunkt {
                    at: MusicalTime::ZERO,
                    wert,
                    kurve: crate::projekt::automation::Kurve::Linear,
                }],
            };
            let mut g = Gruppenbus::neu(&p, 48_000, vec![bahn], &[]).unwrap();
            let index = g
                .index(&InstrumentBusAdresse {
                    track: target,
                    pfad: vec![],
                })
                .unwrap();
            let mut reference =
                KanonischerKanal::neu(&g.busse[index].basis, 48_000, 120.0).unwrap();
            reference.effekt_parameter(&id, parameter, wert);
            let mut input = vec![(0.0, 0.0); g.anzahl()];
            let mut out = vec![(0.0, 0.0); g.roots.len()];
            let root = g.busse[index].root.unwrap();
            let mut unterschied = 0.0f32;
            let mut statisch = KanonischerKanal::neu(&g.busse[index].basis, 48_000, 120.0).unwrap();
            for frame in 0..25_000 {
                if frame == 24_000 {
                    reference.effekt_parameter(&id, parameter, basis);
                }
                // Pegelsprung plus Stille macht auch Attack, Release und Knie messbar.
                let sample = if frame < 12_000 {
                    0.4
                } else if frame < 18_000 {
                    0.2
                } else {
                    0.0
                };
                input[index] = (sample, -sample);
                g.schritt(frame, &input, &mut out).unwrap();
                let erwartet = reference.schritt(sample, -sample);
                assert_eq!(out[root], erwartet, "{parameter}, Frame {frame}");
                let normal = statisch.schritt(sample, -sample);
                unterschied += (normal.0 - out[root].0).abs();
            }
            assert!(unterschied > 0.001, "{parameter} muss wirklich wirken");
        }
    }

    /// Der Render fährt eine Verzerrerbahn wie der Kanal mit denselben Werten: Der Gruppenbus setzt den Bahnwert
    /// je Frame, danach den Basiswert; die Kette rampt jeden Wert nach dem Abstand der Werte (je Frame: 5 ms). Ein
    /// Kanal, dem man je Frame dieselben Werte gibt, klingt Bit für Bit gleich. Kontrolle: ohne Bahn klingt es
    /// anders.
    #[test]
    fn verzerrer_bahn_im_render_gleich_dem_kanal_mit_denselben_werten() {
        use crate::projekt::EffectKind;
        let (mut p, target, _) = projekt_c();
        let effect = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id == target)
            .unwrap()
            .channel
            .effects[0];
        effect.kind = EffectKind::DistortionChain;
        effect.mix = 0.8;
        effect.parameters =
            crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::DistortionChain);
        let id = effect.id.clone();
        let bahn = ArrangementAutomation {
            track: target.clone(),
            effect_id: Some(id.clone()),
            rhythmisch: false,
            pfad: vec![],
            parameter: "distortionDb".into(),
            anfang: MusicalTime::ZERO,
            ende: MusicalTime::ticks(960),
            punkte: vec![crate::projekt::planung::ArrangementPunkt {
                at: MusicalTime::ZERO,
                wert: 36.0,
                kurve: crate::projekt::automation::Kurve::Linear,
            }],
        };
        let mut g = Gruppenbus::neu(&p, 48_000, vec![bahn], &[]).unwrap();
        let index = g
            .index(&InstrumentBusAdresse {
                track: target,
                pfad: vec![],
            })
            .unwrap();
        let mut reference = KanonischerKanal::neu(&g.busse[index].basis, 48_000, 120.0).unwrap();
        let mut statisch = KanonischerKanal::neu(&g.busse[index].basis, 48_000, 120.0).unwrap();
        let mut input = vec![(0.0, 0.0); g.anzahl()];
        let mut out = vec![(0.0, 0.0); g.roots.len()];
        let root = g.busse[index].root.unwrap();
        let mut unterschied = 0.0f32;
        for frame in 0..30_000 {
            reference.effekt_parameter(
                &id,
                "distortionDb",
                if frame < 24_000 { 36.0 } else { 24.0 },
            );
            let sample = 0.3 * (2.0 * ((frame as f32 * 55.0 / 48_000.0) % 1.0) - 1.0);
            input[index] = (sample, -sample);
            g.schritt(frame, &input, &mut out).unwrap();
            let erwartet = reference.schritt(sample, -sample);
            assert_eq!(out[root], erwartet, "Frame {frame}");
            unterschied += (statisch.schritt(sample, -sample).0 - out[root].0).abs();
        }
        assert!(unterschied > 0.01, "die Bahn muss wirken");
    }

    /// Eine Bewegung im Takt beginnt an der Lage im Stück. Kontrolle: Ein Einstieg ohne die Lage — derselbe
    /// Ton ab Frame 0 — klingt anders.
    #[test]
    fn bewegung_im_takt_steigt_an_der_lage_im_stueck_ein() {
        use crate::projekt::EffectKind;
        let (mut p, target, _) = projekt_c();
        let effect = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id == target)
            .unwrap()
            .channel
            .effects[0];
        effect.kind = EffectKind::Movement;
        effect.mix = 1.0;
        effect.parameters =
            crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::Movement);
        effect
            .parameters
            .insert("mode".into(), serde_json::json!("tremolo"));
        effect
            .parameters
            .insert("rateBeats".into(), serde_json::json!(4.0));
        let ton = |frame: u64| 0.4 * (std::f32::consts::TAU * (frame % 16) as f32 / 16.0).sin();
        let lauf = |ab: u64, versatz: u64| -> Vec<f32> {
            let mut g = Gruppenbus::neu(&p, 48_000, vec![], &[]).unwrap();
            let index = g
                .index(&InstrumentBusAdresse {
                    track: target.clone(),
                    pfad: vec![],
                })
                .unwrap();
            let root = g.busse[index].root.unwrap();
            let mut input = vec![(0.0, 0.0); g.anzahl()];
            let mut out = vec![(0.0, 0.0); g.roots.len()];
            (ab..60_000)
                .map(|frame| {
                    input[index] = (ton(frame), ton(frame));
                    g.schritt(frame - versatz, &input, &mut out).unwrap();
                    out[root].0
                })
                .collect()
        };
        let abstand = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max)
        };
        let ganz = lauf(0, 0);
        let spaet = lauf(30_000, 0);
        let vorn = lauf(30_000, 30_000);
        let eingeschwungen = 4_800;
        let ist = abstand(&ganz[30_000 + eingeschwungen..], &spaet[eingeschwungen..]);
        assert!(ist < 1.0e-3, "Einstieg mitten im Stück: {ist}");
        let gegen = abstand(&ganz[30_000 + eingeschwungen..], &vorn[eingeschwungen..]);
        assert!(gegen > 0.05, "Kontrolle: {gegen}");
    }

    fn projekt() -> Project {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.automation.clear();
        for pat in &mut p.patterns {
            pat.automation_ids.clear();
        }
        for c in &mut p.clips {
            c.fades.minimum_ms = 0.0;
        }
        for t in &mut p.tracks {
            t.channel = ChannelSettings::default();
            if let TrackContent::Instrument { instrument } = &mut t.content {
                instrument.name = "sub".into();
            }
        }
        p
    }
    /// Eine Pegelfahrt auf den Master (eine Kennung, die es gibt — die Prüfung des Dokuments lässt sie durch — aber
    /// keine Spur) wird mit Satz abgewiesen. Kontrolle: dieselbe Fahrt auf der Spur geht durch, und eine
    /// ausgeschaltete Fahrt auf den Master stört nicht.
    #[test]
    fn eine_pegelfahrt_ohne_spur_als_ziel_wird_gemeldet() {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            "ziel",
        )
        .unwrap();
        let spur = p.arrangements[0].track_ids[0].clone();
        let lane = |ziel: ObjectId, enabled: bool| crate::projekt::AutomationLane {
            id: ObjectId("fahrt".into()),
            target_id: ziel,
            effect_id: None,
            parameter: "spurPegel".into(),
            enabled,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: ObjectId("punkt".into()),
                at: MusicalTime::ZERO,
                value: 0.25,
                curve: "linear".into(),
            }],
            rhythmus: None,
        };
        p.automation = vec![lane(p.master.id.clone(), true)];
        p.validate()
            .expect("das Dokument selbst ist gültig: das Ziel gibt es");
        let fehler = Gruppenbus::neu(&p, 48_000, Vec::new(), &[])
            .err()
            .expect("eine Fahrt ohne Spur darf nicht still durchgehen");
        assert!(
            fehler.contains("fahrt") && fehler.contains("keine Spur"),
            "der Satz nennt die Fahrt und den Grund: {fehler}"
        );
        p.automation = vec![lane(spur, true)];
        assert!(
            Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).is_ok(),
            "auf der Spur"
        );
        p.automation = vec![lane(p.master.id.clone(), false)];
        assert!(
            Gruppenbus::neu(&p, 48_000, Vec::new(), &[]).is_ok(),
            "ausgeschaltet bestimmt sie nichts"
        );
    }
    #[test]
    fn gruppenautomation_behaelt_subticks_bei_grossem_instanzversatz() {
        let start = MusicalTime {
            tick: 1_000_000_000_000,
            sub_tick: 123,
        };
        let delta = MusicalTime {
            tick: 0,
            sub_tick: 2,
        };
        let ende = crate::projekt::planung::zeit_addieren(start, delta).unwrap();
        assert_eq!(
            ende,
            MusicalTime {
                tick: start.tick,
                sub_tick: 125
            }
        );
        let punkt = |at, wert| crate::projekt::planung::ArrangementPunkt {
            at,
            wert,
            kurve: crate::projekt::automation::Kurve::Linear,
        };
        let mitte = MusicalTime {
            tick: start.tick,
            sub_tick: 124,
        };
        assert_eq!(
            automationswert(&[punkt(start, 0.0), punkt(ende, 1.0)], mitte),
            Some(0.5)
        );
        let carry = crate::projekt::planung::zeit_addieren(
            MusicalTime {
                tick: -2,
                sub_tick: u32::MAX,
            },
            MusicalTime {
                tick: 0,
                sub_tick: 2,
            },
        )
        .unwrap();
        assert_eq!(
            carry,
            MusicalTime {
                tick: -1,
                sub_tick: 1
            }
        );
    }
    #[test]
    fn audio_und_echte_pattern_gehen_gemeinsam_einmal_durch_den_gruppen_eq() {
        let mut p = projekt();
        p.tracks
            .iter_mut()
            .find(|t| t.id.0 == "aussen-spur")
            .unwrap()
            .channel
            .eq = [0.7, 0.35, 0.6];
        let plan = compile_arrangement_pattern_plan(&p, 48000).unwrap();
        let mut g = Gruppenbus::neu(&p, 48000, plan.arrangement_automation.clone(), &[]).unwrap();
        let pack = crate::audio::mustervorhoeren::rendere_busse(plan, &[], &mut || false).unwrap();
        assert_eq!(pack.abtastrate, 48000);
        assert!(pack.bytes() > 0 && pack.frames > 30000);
        let mapped = pack
            .busse
            .iter()
            .map(|b| {
                g.index(&InstrumentBusAdresse {
                    track: b.track.clone(),
                    pfad: b.pfad.clone(),
                })
                .unwrap()
            })
            .collect::<Vec<_>>();
        let audio = g
            .busse
            .iter()
            .enumerate()
            .filter(|(_, b)| b.adresse.track.0 == "audio")
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        assert!(
            audio.len() > 1,
            "tatsächliche Instanzen müssen getrennte Adressen behalten"
        );
        let mut reference = KanonischerKanal::neu(&g.roots[0].channel, 48000, 120.0).unwrap();
        let mut in_frame = vec![(0.0, 0.0); g.anzahl()];
        let mut roots = vec![(0.0, 0.0); g.roots.len()];
        let mut peak = 0.0f32;
        let mut diff = 0.0f32;
        for n in 0..90000u64 {
            in_frame.fill((0.0, 0.0));
            let mut sum = (0.0, 0.0);
            for (b, &i) in pack.busse.iter().zip(&mapped) {
                let v = b.pcm.frame(n as usize);
                in_frame[i].0 += v.0;
                in_frame[i].1 += v.1;
                sum.0 += v.0;
                sum.1 += v.1;
            }
            for &i in &audio {
                let k = g.busse[i].kante.as_ref().unwrap();
                if (n as i64) >= k.von && (n as i64) < k.bis {
                    let v = (
                        (n as f32 * 0.063).sin() * 0.05,
                        (n as f32 * 0.041).sin() * 0.03,
                    );
                    in_frame[i] = v;
                    sum.0 += v.0;
                    sum.1 += v.1;
                }
            }
            g.schritt(n, &in_frame, &mut roots).unwrap();
            let ref_out = reference.schritt(sum.0, sum.1);
            diff = diff
                .max((roots[0].0 - ref_out.0).abs())
                .max((roots[0].1 - ref_out.1).abs());
            peak = peak.max(roots[0].0.abs());
        }
        assert!(peak > 0.001, "echte Noten und Audiomaterial müssen klingen");
        assert!(
            diff < 1e-5,
            "Gruppenkanal muss auf die gemeinsame Summe einmal wirken: {diff}"
        );
    }
    #[test]
    fn gruppenautomation_interpoliert_musikalisch_ueber_den_temposprung() {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            "gruppen-uhr",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        p.tempo = crate::projekt::TempoMap(vec![
            crate::projekt::zeit::TempoPoint {
                at: MusicalTime::ZERO,
                bpm: 120.0,
            },
            crate::projekt::zeit::TempoPoint {
                at: MusicalTime::ticks(960),
                bpm: 60.0,
            },
        ]);
        let id = p.arrangements[0].track_ids[0].clone();
        let a = ArrangementAutomation {
            track: id,
            effect_id: None,
            rhythmisch: false,
            pfad: Vec::new(),
            parameter: "spurPegel".into(),
            anfang: MusicalTime::ZERO,
            ende: MusicalTime::ticks(3840),
            punkte: vec![
                crate::projekt::planung::ArrangementPunkt {
                    at: MusicalTime::ZERO,
                    wert: 0.0,
                    kurve: crate::projekt::automation::Kurve::Linear,
                },
                crate::projekt::planung::ArrangementPunkt {
                    at: MusicalTime::ticks(1920),
                    wert: 1.0,
                    kurve: crate::projekt::automation::Kurve::Linear,
                },
            ],
        };
        for rate in [44100, 48000, 96000] {
            let mut g = Gruppenbus::neu(&p, rate, vec![a.clone()], &[]).unwrap();
            let mut out = vec![(0.0, 0.0); 1];
            g.schritt(u64::from(rate), &[(0.4, -0.2)], &mut out)
                .unwrap();
            assert!((out[0].0 - 0.3).abs() < 1e-6);
            assert!((out[0].1 + 0.15).abs() < 1e-6);
        }
    }
    #[test]
    fn beschnittener_patternursprung_vor_null_behaelt_die_originalhuelle() {
        let mut p = projekt();
        p.clips
            .iter_mut()
            .find(|c| c.id.0 == "aussen")
            .unwrap()
            .start = MusicalTime::ZERO;
        // Ursprung -200 Ticks, hörbare Note bei +200.
        p.patterns[0].notes[0].start = MusicalTime::ticks(400);
        let plan = compile_arrangement_pattern_plan(&p, 48000).unwrap();
        assert!(
            plan.mix_noten
                .iter()
                .flat_map(|n| &n.huellen)
                .any(|h| h.start_frame < 0)
        );
        let pack = crate::audio::mustervorhoeren::rendere_busse(plan, &[], &mut || false).unwrap();
        assert!(pack.bytes() > 0);
    }
    fn handprojekt() -> (Project, ArrangementAutomation) {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120.0,"spuren":[{}],"clips":[]}),
            "handgraph",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        p.tempo = crate::projekt::TempoMap(vec![
            crate::projekt::zeit::TempoPoint {
                at: MusicalTime::ZERO,
                bpm: 120.0,
            },
            crate::projekt::zeit::TempoPoint {
                at: MusicalTime::ticks(960),
                bpm: 60.0,
            },
        ]);
        let a = ArrangementAutomation {
            track: p.arrangements[0].track_ids[0].clone(),
            effect_id: None,
            rhythmisch: false,
            pfad: Vec::new(),
            parameter: "spurPegel".into(),
            anfang: MusicalTime::ZERO,
            ende: MusicalTime::ticks(3840),
            punkte: vec![
                crate::projekt::planung::ArrangementPunkt {
                    at: MusicalTime::ZERO,
                    wert: 0.2,
                    kurve: crate::projekt::automation::Kurve::Linear,
                },
                crate::projekt::planung::ArrangementPunkt {
                    at: MusicalTime::ticks(1920),
                    wert: 0.9,
                    kurve: crate::projekt::automation::Kurve::Linear,
                },
            ],
        };
        (p, a)
    }
    #[test]
    fn kanonische_hand_und_bericht_halten_rampe_tempo_und_fenster() {
        let (p, a) = handprojekt();
        let h = KanonischeHand {
            track: a.track.clone(),
            hand: super::super::PegelHand::neu(0.6, 0.125, Some(0.75)).unwrap(),
        };
        for rate in [44100, 48000, 96000] {
            let von = rate as usize / 4;
            let bis = rate as usize * 3 / 2;
            let mut g =
                Gruppenbus::neu(&p, rate, vec![a.clone()], std::slice::from_ref(&h)).unwrap();
            let bericht = g.pegelbericht();
            let mut out = [(0.0, 0.0)];
            for n in [
                0,
                von,
                von + 480,
                von + 960,
                bis - 1,
                bis,
                bis + 480,
                bis + 960,
            ] {
                let sekunden = n as f64 / f64::from(rate);
                let viertel = if sekunden <= 0.5 {
                    sekunden * 2.0
                } else {
                    1.0 + sekunden - 0.5
                };
                let fahrt = (0.2 + 0.7 * (viertel / 2.0).min(1.0)) as f32;
                let anteil = (((n as f64 - von as f64) / 960.0).clamp(0.0, 1.0)
                    * (1.0 - ((n as f64 - bis as f64) / 960.0).clamp(0.0, 1.0)))
                    as f32;
                let erwartet = fahrt + (0.6 - fahrt) * anteil;
                g.schritt(n as u64, &[(0.4, -0.2)], &mut out).unwrap();
                assert!(
                    (out[0].0 - 0.4 * erwartet).abs() < 1e-6,
                    "rate={rate}, frame={n}"
                );
                assert!((out[0].1 + 0.2 * erwartet).abs() < 1e-6);
                let (spur, w) = bericht.werte(n as u64).next().unwrap();
                assert_eq!(spur, 0);
                assert!((w.ist - erwartet).abs() < 1e-6);
                let hand = n >= von && n < bis;
                assert_eq!(
                    w.schreiber,
                    if hand {
                        super::super::PegelSchreiber::Hand
                    } else {
                        super::super::PegelSchreiber::Fahrt
                    }
                );
                assert!((w.soll - if hand { 0.6 } else { fahrt }).abs() < 1e-6);
                // Ein unabhängig begonnenes Fenster muss denselben Istwert liefern.
                let mut fenster =
                    Gruppenbus::neu(&p, rate, vec![a.clone()], std::slice::from_ref(&h)).unwrap();
                let mut frisch = [(0.0, 0.0)];
                fenster
                    .schritt(n as u64, &[(0.4, -0.2)], &mut frisch)
                    .unwrap();
                assert_eq!(out, frisch);
            }
        }
    }
    #[test]
    fn hand_erfordert_eindeutiges_tatsaechliches_rootziel_mit_fahrt() {
        let (p, a) = handprojekt();
        let h = KanonischeHand {
            track: a.track.clone(),
            hand: super::super::PegelHand::neu(0.6, 0.0, None).unwrap(),
        };
        assert!(Gruppenbus::neu(&p, 48000, vec![a.clone()], &[h.clone(), h.clone()]).is_err());
        assert!(Gruppenbus::neu(&p, 48000, Vec::new(), std::slice::from_ref(&h)).is_err());
        let mut fremd = h.clone();
        fremd.track = ObjectId("fremd".into());
        assert!(Gruppenbus::neu(&p, 48000, vec![a.clone()], &[fremd]).is_err());
        let mut defekt = h;
        defekt.hand.bis = Some(-1.0);
        assert!(Gruppenbus::neu(&p, 48000, vec![a], &[defekt]).is_err());
    }
    #[test]
    fn eingefrorener_root_stem_erhaelt_keine_zweite_automation_und_keinen_bericht() {
        let (mut p, a) = handprojekt();
        let quelle = projekt();
        let mut original = quelle
            .clips
            .iter()
            .find(|c| matches!(&c.content, ClipContent::Audio { .. }))
            .unwrap()
            .clone();
        p.sources = quelle.sources;
        original.id = ObjectId("freeze-original".into());
        original.arrangement_id = p.root_arrangement_id.clone();
        original.track_id = a.track.clone();
        // Ein gültiges Audiooriginal isoliert hier die bereits eingerechnete Fahrt.
        original.start = MusicalTime::ZERO;
        original.duration = MusicalTime::ticks(960);
        original.processing = vec![crate::projekt::Processing {
            id: ObjectId("freeze-marke".into()),
            kind: crate::projekt::ProcessingKind::Freeze,
            enabled: true,
            parameters: crate::projekt::Parameters::new(),
            source_range: None,
            frequency_range_hz: None,
            result_source_id: None,
        }];
        p.clips.push(original);
        let mut g = Gruppenbus::neu(&p, 48000, vec![a.clone()], &[]).unwrap();
        let mut out = [(0.0, 0.0)];
        g.schritt(48000, &[(0.4, -0.2)], &mut out).unwrap();
        assert_eq!(out, [(0.4, -0.2)], "Fahrt ist schon im Freeze-PCM");
        assert_eq!(g.pegelbericht().werte(48000).count(), 0);
        let h = KanonischeHand {
            track: a.track,
            hand: super::super::PegelHand::neu(0.6, 0.0, None).unwrap(),
        };
        assert!(Gruppenbus::neu(&p, 48000, vec![], &[h]).is_err());
    }
}
