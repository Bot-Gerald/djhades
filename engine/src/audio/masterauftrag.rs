//! Unveränderlicher, benannter Masterauftrag für Export und fertiges Vorhören. Alle
//! Klangparameter werden vor dem Hintergrundjob aufgelöst und im Projekt gespeichert.
use super::Effekttyp;
use super::dsp::{self, Band, Filterart};
use super::master::{Mastermodus, Masterqualitaet};
use super::mastermix::Mastermix;
use crate::commands::AudioBefehl;
use crate::projekt::{EffectKind, FilterKind, MasterQuality, ObjectId, Project};
use serde::{Deserialize, Serialize};

pub const MASTER_AUFTRAG_SCHLUESSEL: &str = "hades.masterAuftrag";

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "camelCase", deny_unknown_fields)]
pub enum MasterQuelle {
    AktuellesPult,
    Projektmaster {
        #[serde(rename = "projektId")]
        projekt_id: ObjectId,
        revision: u64,
        #[serde(rename = "tempoBpm")]
        tempo_bpm: f64,
    },
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MasterEffekt {
    pub typ: EffectKind,
    pub send: f32,
    pub zeit_s: f32,
    /// Echo: bereits aufgelöste Rückkopplung; Hall: Raumlänge.
    pub laenge: f32,
    pub daempfung: f32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MasterZustand {
    pub eq_gain: [f32; 3],
    pub filter_typ: FilterKind,
    pub filter: f32,
    pub guete: f32,
    pub limiter: u8,
    pub modus: Mastermodus,
    pub drive_linear: f32,
    pub qualitaet: MasterQuality,
    pub effekt: MasterEffekt,
    pub gain_db: f32,
}
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MasterSchnappschuss {
    pub version: u8,
    pub id: ObjectId,
    pub name: String,
    pub quelle: MasterQuelle,
    pub zustand: MasterZustand,
}

fn filter_art(typ: FilterKind) -> Filterart {
    match typ {
        FilterKind::Sweep => Filterart::Sweep,
        FilterKind::Lp => Filterart::Tief,
        FilterKind::Hp => Filterart::Hoch,
        FilterKind::Bp => Filterart::Band,
    }
}
fn filter_kind(art: Filterart) -> FilterKind {
    match art {
        Filterart::Sweep => FilterKind::Sweep,
        Filterart::Tief => FilterKind::Lp,
        Filterart::Hoch => FilterKind::Hp,
        Filterart::Band => FilterKind::Bp,
    }
}
impl MasterSchnappschuss {
    /// Aus derselben vollständigen Befehlsfolge wie der tatsächliche Callback-Neuaufbau.
    /// Unvollständige Folgen erhalten keine geratenen Standardwerte.
    pub fn aus_befehlen(
        id: ObjectId,
        name: String,
        quelle: MasterQuelle,
        befehle: impl IntoIterator<Item = AudioBefehl>,
    ) -> Result<Self, String> {
        let mut z = MasterZustand {
            eq_gain: [1.0; 3],
            filter_typ: FilterKind::Sweep,
            filter: 0.0,
            guete: 0.707,
            limiter: 0,
            modus: Mastermodus::Transparent,
            drive_linear: 1.0,
            qualitaet: MasterQuality::Standard,
            effekt: MasterEffekt {
                typ: EffectKind::Echo,
                send: 0.0,
                zeit_s: 0.0,
                laenge: 0.0,
                daempfung: 0.0,
            },
            gain_db: 0.0,
        };
        let mut vorhanden = 0u8;
        for b in befehle {
            match b {
                AudioBefehl::MasterEqGain(band, gain) => {
                    let n = band.index();
                    z.eq_gain[n] = gain;
                    vorhanden |= 1 << n;
                }
                AudioBefehl::MasterFilter(art, wert, guete) => {
                    z.filter_typ = filter_kind(art);
                    z.filter = wert;
                    z.guete = guete;
                    vorhanden |= 8;
                }
                AudioBefehl::LimiterSetzen(stufe) => {
                    z.limiter = stufe;
                    vorhanden |= 16;
                }
                AudioBefehl::MasterAusgang(modus, drive, qualitaet) => {
                    z.modus = modus;
                    z.drive_linear = drive;
                    z.qualitaet = match qualitaet {
                        Masterqualitaet::Standard => MasterQuality::Standard,
                        Masterqualitaet::Oversampled4x => MasterQuality::Oversampled4x,
                    };
                    vorhanden |= 32;
                }
                AudioBefehl::EffektSetzen {
                    typ,
                    send,
                    zeit_s,
                    laenge,
                    daempfung,
                } => {
                    z.effekt = MasterEffekt {
                        typ: match typ {
                            Effekttyp::Echo => EffectKind::Echo,
                            Effekttyp::Hall => EffectKind::Hall,
                        },
                        send,
                        zeit_s,
                        laenge,
                        daempfung,
                    };
                    vorhanden |= 64;
                }
                AudioBefehl::MasterGainDb(db) => {
                    z.gain_db = db;
                    vorhanden |= 128;
                }
                _ => {}
            }
        }
        if vorhanden != u8::MAX {
            return Err("Masterauftrag enthält nicht alle acht Masterwerte".into());
        }
        let auftrag = Self {
            version: 1,
            id,
            name,
            quelle,
            zustand: z,
        };
        auftrag.pruefe()?;
        Ok(auftrag)
    }
    /// Projektmaster: gleiche DSP-Befehle; das Effekt-Bezugstempo wird ausdrücklich mit gespeichert.
    pub fn aus_projekt(
        p: &Project,
        id: ObjectId,
        name: String,
        tempo_bpm: f64,
    ) -> Result<Self, String> {
        p.validate()?;
        if !tempo_bpm.is_finite() || !(20.0..=400.0).contains(&tempo_bpm) {
            return Err("Projektmaster braucht ein gültiges Bezugstempo".into());
        }
        if p.mixer
            .master_effect
            .as_ref()
            .is_some_and(|effect| effect.kind.ist_vollsignal_insert())
        {
            return Err("Filter, Saettigung und Kompressor sind keine Master-Send-Effekte".into());
        }
        let c = &p.master.channel;
        if c.pan != 0.0 || c.mute || c.solo || c.effects.iter().any(|e| e.enabled && !e.bypassed) {
            return Err("Projektmaster enthält Panorama, Mute/Solo oder eine zusätzliche Effektkette; diese zuerst als Audio rendern".into());
        }
        if c.filter.crossover_hz != [f64::from(dsp::TRENNUNG_1_HZ), f64::from(dsp::TRENNUNG_2_HZ)] {
            return Err("Projektmaster braucht die Master-Trennfrequenzen 250 und 2500 Hz".into());
        }
        let mut befehle = Vec::with_capacity(8);
        for (band, knopf) in [Band::Tief, Band::Mitte, Band::Hoch].into_iter().zip(c.eq) {
            befehle.push(AudioBefehl::MasterEqGain(
                band,
                dsp::knopf_zu_gain(
                    knopf as f32,
                    c.isolator,
                    c.filter.boost_db as f32,
                    c.filter.cut_db as f32,
                ),
            ));
        }
        befehle.push(AudioBefehl::MasterFilter(
            filter_art(c.filter.kind),
            c.filter.position as f32,
            c.filter.resonance as f32,
        ));
        befehle.push(AudioBefehl::LimiterSetzen(p.master.limiter.level));
        befehle.push(AudioBefehl::MasterAusgang(
            p.master.mode,
            dsp::db_zu_linear(p.master.drive_db as f32),
            match p.master.quality {
                MasterQuality::Standard => Masterqualitaet::Standard,
                MasterQuality::Oversampled4x => Masterqualitaet::Oversampled4x,
            },
        ));
        let effekt = p.mixer.master_effect.as_ref();
        if effekt.is_some_and(|e| e.enabled && !e.bypassed && !e.parameters.is_empty()) {
            return Err("Projektmaster enthält nicht aufgelöste Effektparameter; diese zuerst als Audio rendern".into());
        }
        let typ = effekt.map_or(EffectKind::Echo, |e| e.kind);
        let send = effekt
            .filter(|e| e.enabled && !e.bypassed)
            .map_or(0.0, |e| e.mix * c.effect_send) as f32;
        let zeit = effekt.map_or(0.0, |e| super::dsp_sekunden_aus_beats(tempo_bpm, e.beats));
        let laenge = effekt.map_or(0.0, |e| match typ {
            EffectKind::Echo => super::dsp_rueckkopplung_aus_nachhall(zeit, e.length),
            EffectKind::Hall => e.length as f32,
            _ => 0.0,
        });
        befehle.push(AudioBefehl::EffektSetzen {
            typ: match typ {
                EffectKind::Echo => Effekttyp::Echo,
                EffectKind::Hall => Effekttyp::Hall,
                _ => {
                    return Err("Master unterstuetzt nur Echo und Hall als Send-Effekt".into());
                }
            },
            send,
            zeit_s: zeit as f32,
            laenge,
            daempfung: effekt.map_or(0.0, |e| e.damping as f32),
        });
        befehle.push(AudioBefehl::MasterGainDb((c.gain_db + c.trim_db) as f32));
        Self::aus_befehlen(
            id,
            name,
            MasterQuelle::Projektmaster {
                projekt_id: p.id.clone(),
                revision: p.edit_revision,
                tempo_bpm,
            },
            befehle,
        )
    }
    pub fn pruefe(&self) -> Result<(), String> {
        if self.version != 1
            || !self.id.valid()
            || self.name.trim().is_empty()
            || self.name.len() > 200
            || self.name.chars().any(char::is_control)
        {
            return Err(
                "Masterauftrag braucht Version1, gültige Kennung und sichtbaren Namen".into(),
            );
        }
        if !matches!(self.zustand.effekt.typ, EffectKind::Echo | EffectKind::Hall) {
            return Err("Masterauftrag unterstuetzt nur Echo und Hall als Send-Effekt".into());
        }
        if let MasterQuelle::Projektmaster {
            projekt_id,
            tempo_bpm,
            ..
        } = &self.quelle
            && (!projekt_id.valid()
                || !tempo_bpm.is_finite()
                || !(20.0..=400.0).contains(tempo_bpm))
        {
            return Err("Masterauftrag enthält eine ungültige Projektquelle".into());
        }
        let z = &self.zustand;
        let e = &z.effekt;
        if z.eq_gain
            .iter()
            .any(|v| !v.is_finite() || !(0.0..=dsp::db_zu_linear(12.0)).contains(v))
            || !z.filter.is_finite()
            || !(-1.0..=1.0).contains(&z.filter)
            || !z.guete.is_finite()
            || !(0.5..=4.0).contains(&z.guete)
            || usize::from(z.limiter) > super::master::LIMITER_STUFEN_DB.len()
            || !z.drive_linear.is_finite()
            || !(1.0..=dsp::db_zu_linear(24.0)).contains(&z.drive_linear)
            || !z.gain_db.is_finite()
            || !(-72.0..=26.0).contains(&z.gain_db)
            || !e.send.is_finite()
            || !(0.0..=1.0).contains(&e.send)
            || !e.zeit_s.is_finite()
            || !(0.0..=24.0).contains(&e.zeit_s)
            || !e.laenge.is_finite()
            || !(0.0..=20.0).contains(&e.laenge)
            || (e.typ == EffectKind::Echo && e.laenge > 0.99)
            || !matches!(e.typ, EffectKind::Echo | EffectKind::Hall)
            || !e.daempfung.is_finite()
            || !(0.0..=1.0).contains(&e.daempfung)
        {
            return Err("Masterauftrag enthält ungültige Klangparameter".into());
        }
        Ok(())
    }
    pub fn mastermix(&self) -> Result<Mastermix, String> {
        self.pruefe()?;
        let z = &self.zustand;
        let e = &z.effekt;
        let mut b = Vec::with_capacity(8);
        for (band, gain) in [Band::Tief, Band::Mitte, Band::Hoch]
            .into_iter()
            .zip(z.eq_gain)
        {
            b.push(AudioBefehl::MasterEqGain(band, gain));
        }
        b.push(AudioBefehl::MasterFilter(
            filter_art(z.filter_typ),
            z.filter,
            z.guete,
        ));
        b.push(AudioBefehl::LimiterSetzen(z.limiter));
        b.push(AudioBefehl::MasterAusgang(
            z.modus,
            z.drive_linear,
            match z.qualitaet {
                MasterQuality::Standard => Masterqualitaet::Standard,
                MasterQuality::Oversampled4x => Masterqualitaet::Oversampled4x,
            },
        ));
        b.push(AudioBefehl::EffektSetzen {
            typ: match e.typ {
                EffectKind::Echo => Effekttyp::Echo,
                EffectKind::Hall => Effekttyp::Hall,
                _ => {
                    return Err(
                        "Masterauftrag unterstuetzt nur Echo und Hall als Send-Effekt".into(),
                    );
                }
            },
            send: e.send,
            zeit_s: e.zeit_s,
            laenge: e.laenge,
            daempfung: e.daempfung,
        });
        b.push(AudioBefehl::MasterGainDb(z.gain_db));
        Ok(Mastermix::aus_befehlen(b))
    }
    pub fn in_projekt_speichern(&self, p: &mut Project) -> Result<(), String> {
        self.pruefe()?;
        p.extensions.insert(
            MASTER_AUFTRAG_SCHLUESSEL.into(),
            serde_json::to_value(self).map_err(|e| e.to_string())?,
        );
        Ok(())
    }
}
/// Fehlende alte Projekte bleiben lesbar; ein vorhandener beschädigter Auftrag wird abgewiesen.
pub fn gespeicherter_auftrag(p: &Project) -> Result<Option<MasterSchnappschuss>, String> {
    let Some(raw) = p.extensions.get(MASTER_AUFTRAG_SCHLUESSEL) else {
        return Ok(None);
    };
    let auftrag: MasterSchnappschuss =
        serde_json::from_value(raw.clone()).map_err(|e| e.to_string())?;
    auftrag.pruefe()?;
    Ok(Some(auftrag))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn projekt() -> Project {
        Project::with_id(ObjectId("masterprojekt".into()), "Masterprojekt".into())
    }
    #[test]
    fn gespeicherter_benannter_master_bleibt_bei_spaeteren_projektbewegungen_gleich() {
        let mut p = projekt();
        p.master.mode = Mastermodus::Saturator;
        p.master.drive_db = 9.0;
        p.master.channel.eq = [0.7, 0.5, 0.4];
        p.master.channel.gain_db = -3.0;
        p.mixer.master_effect = Some(crate::projekt::Effect {
            id: ObjectId("echo".into()),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.17,
            beats: 0.5,
            length: 1.4,
            damping: 0.4,
            parameters: crate::projekt::Parameters::new(),
        });
        let a = MasterSchnappschuss::aus_projekt(
            &p,
            ObjectId("aufnahme-a".into()),
            "Projektmaster vor Export".into(),
            110.0,
        )
        .unwrap();
        a.in_projekt_speichern(&mut p).unwrap();
        let daten = serde_json::to_vec(&p).unwrap();
        let mut geladen: Project = serde_json::from_slice(&daten).unwrap();
        geladen.master.drive_db = 24.0;
        geladen.master.channel.gain_db = -25.0;
        geladen.mixer.master_effect = None;
        let wieder = gespeicherter_auftrag(&geladen).unwrap().unwrap();
        assert_eq!(a, wieder);
        let pcm: Vec<f32> = (0..2000)
            .flat_map(|n| [(n as f32 * 0.13).sin() * 0.2, (n as f32 * 0.17).sin() * 0.3])
            .collect();
        let links =
            super::super::mastermix::rendere(&pcm, 48_000, &a.mastermix().unwrap(), &mut || false)
                .unwrap();
        let rechts = super::super::mastermix::rendere(
            &pcm,
            48_000,
            &wieder.mastermix().unwrap(),
            &mut || false,
        )
        .unwrap();
        assert_eq!(
            links, rechts,
            "derselbe gespeicherte Auftrag ergibt dieselbe Masterdatei"
        );
        let anders = MasterSchnappschuss::aus_projekt(
            &geladen,
            ObjectId("aufnahme-b".into()),
            "neuer Stand".into(),
            110.0,
        )
        .unwrap();
        let anders = super::super::mastermix::rendere(
            &pcm,
            48_000,
            &anders.mastermix().unwrap(),
            &mut || false,
        )
        .unwrap();
        assert!(links.iter().zip(anders).any(|(a, b)| (a - b).abs() > 1e-3));
    }
    #[test]
    fn unvollstaendiger_oder_manipulierter_auftrag_wird_nicht_geraten() {
        assert!(
            MasterSchnappschuss::aus_befehlen(
                ObjectId("unvollstaendig".into()),
                "Stand".into(),
                MasterQuelle::AktuellesPult,
                [AudioBefehl::MasterGainDb(-3.0)]
            )
            .is_err()
        );
        let p = projekt();
        let mut a = MasterSchnappschuss::aus_projekt(
            &p,
            ObjectId("aufnahme".into()),
            "Stand".into(),
            120.0,
        )
        .unwrap();
        a.zustand.effekt.zeit_s = f32::NAN;
        assert!(a.mastermix().is_err());
        let mut kaputt = p.clone();
        kaputt.extensions.insert(
            MASTER_AUFTRAG_SCHLUESSEL.into(),
            serde_json::json!({"version":1}),
        );
        assert!(gespeicherter_auftrag(&kaputt).is_err());
        assert!(gespeicherter_auftrag(&p).unwrap().is_none());
    }
    #[test]
    fn projektmaster_effekt_wird_vor_render_mit_dem_benannten_tempo_aufgeloest() {
        let mut p = projekt();
        p.mixer.master_effect = Some(crate::projekt::Effect {
            id: ObjectId("echo".into()),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.3,
            beats: 2.0,
            length: 3.0,
            damping: 0.5,
            parameters: crate::projekt::Parameters::new(),
        });
        let a = MasterSchnappschuss::aus_projekt(
            &p,
            ObjectId("aufnahme".into()),
            "110 BPM".into(),
            110.0,
        )
        .unwrap();
        assert!((a.zustand.effekt.zeit_s - 120.0 / 110.0).abs() < 1e-6);
        assert_eq!(
            a.zustand.effekt.laenge,
            super::super::dsp_rueckkopplung_aus_nachhall(120.0 / 110.0, 3.0)
        );
        p.master.channel.pan = 0.2;
        assert!(
            MasterSchnappschuss::aus_projekt(
                &p,
                ObjectId("aufnahme".into()),
                "unvollständiger Weg".into(),
                110.0
            )
            .is_err()
        );
    }

    #[test]
    fn masterauftrag_behaelt_alle_tatsaechlichen_limiterstufen() {
        let mut p = projekt();
        for stufe in 0..=super::super::master::LIMITER_STUFEN_DB.len() as u8 {
            p.master.limiter.level = stufe;
            let mut a = MasterSchnappschuss::aus_projekt(
                &p,
                ObjectId(format!("limiter-{stufe}")),
                "Limiter".into(),
                120.0,
            )
            .unwrap();
            assert_eq!(a.zustand.limiter, stufe);
            assert!(a.mastermix().is_ok());
            a.zustand.limiter = super::super::master::LIMITER_STUFEN_DB.len() as u8 + 1;
            assert!(a.pruefe().is_err());
        }
    }
}
