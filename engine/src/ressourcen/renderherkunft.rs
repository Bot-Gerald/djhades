//! Unveraenderliche Renderfassungen aus bereits gehaltenen Quellen. Nur Worker.
use super::dateifassung::Dateifassung;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;

pub const PARAMETER: &str = "renderHerkunft";

/// Dezimal-/Hextexte bewahren die komplette Kennung auch durch JavaScript-JSON.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Renderfassung {
    pub pfad: PathBuf,
    pub laenge: String,
    pub geaendert_ns: String,
    pub aenderungszeit: Option<String>,
    pub inhaltsprobe: String,
    pub inhaltshash: Option<String>,
}
impl Renderfassung {
    pub fn aus(f: &Dateifassung) -> Self {
        Self {
            pfad: f.kanonischer_pfad.clone(),
            laenge: f.laenge.to_string(),
            geaendert_ns: f.geaendert_ns.to_string(),
            aenderungszeit: f.aenderungszeit.map(|n| n.to_string()),
            inhaltsprobe: format!("{:032x}", f.inhaltsprobe),
            inhaltshash: f.inhaltshash.map(|n| format!("{n:032x}")),
        }
    }
    pub fn lesen(&self) -> Option<Dateifassung> {
        Some(Dateifassung {
            kanonischer_pfad: self.pfad.clone(),
            laenge: self.laenge.parse().ok()?,
            geaendert_ns: self.geaendert_ns.parse().ok()?,
            aenderungszeit: self
                .aenderungszeit
                .as_ref()
                .map(|n| n.parse())
                .transpose()
                .ok()?,
            inhaltsprobe: u128::from_str_radix(&self.inhaltsprobe, 16).ok()?,
            inhaltshash: self
                .inhaltshash
                .as_ref()
                .map(|n| u128::from_str_radix(n, 16))
                .transpose()
                .ok()?,
        })
    }
    fn bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.pfad.as_os_str().len() as u64 * 2
            + self.laenge.len() as u64
            + self.geaendert_ns.len() as u64
            + self.aenderungszeit.as_ref().map_or(0, |s| s.len()) as u64
            + self.inhaltsprobe.len() as u64
            + self.inhaltshash.as_ref().map_or(0, |s| s.len()) as u64
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Renderquelle {
    /// None nur fuer den Dateiexport ohne kanonische Source-ID.
    pub source_id: Option<String>,
    pub fassung: Renderfassung,
}
impl Renderquelle {
    pub fn aus(source_id: Option<String>, fassung: &Dateifassung) -> Self {
        Self {
            source_id,
            fassung: Renderfassung::aus(fassung),
        }
    }
    pub fn bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.source_id.as_ref().map_or(0, |s| s.capacity()) as u64
            + self.fassung.bytes()
    }
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Renderkontext {
    pub projekt: String,
    pub revision: String,
    pub edit_revision: u64,
    pub spur_id: Option<String>,
    pub datei: Option<PathBuf>,
}
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Renderherkunft {
    pub v: u8,
    pub quellen: Vec<Renderquelle>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub kontext: Option<Renderkontext>,
}
impl Default for Renderherkunft {
    fn default() -> Self {
        Self {
            v: 1,
            quellen: Vec::new(),
            kontext: None,
        }
    }
}
impl Renderherkunft {
    pub fn aufnehmen(&mut self, quelle: Renderquelle) -> Result<(), String> {
        if let Some(alt) = self.quellen.iter().find(|q| {
            q.source_id == quelle.source_id
                && (quelle.source_id.is_some() || q.fassung.pfad == quelle.fassung.pfad)
        }) {
            if alt != &quelle {
                return Err("Ein Render las mehrere Fassungen derselben Quelle".into());
            }
        } else {
            self.quellen.push(quelle);
        }
        Ok(())
    }
    pub fn erweitern(&mut self, andere: &Self) -> Result<(), String> {
        for q in &andere.quellen {
            self.aufnehmen(q.clone())?;
        }
        Ok(())
    }
    pub fn pruefen(&self) -> Result<(), String> {
        if self.v != 1 || self.quellen.len() > crate::projekt::MAX_CLIPS * 4 {
            return Err("Unbekannte oder zu grosse Renderherkunft".into());
        }
        let mut ids = std::collections::HashSet::new();
        let mut pfade = std::collections::HashSet::new();
        for q in &self.quellen {
            if q.fassung.lesen().is_none()
                || !q.fassung.pfad.is_absolute()
                || match &q.source_id {
                    Some(id) => !ids.insert(id),
                    None => !pfade.insert(&q.fassung.pfad),
                }
            {
                return Err("Unvollstaendige oder doppelte Renderherkunft".into());
            }
        }
        Ok(())
    }
    pub fn bytes(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.quellen.capacity() as u64 * std::mem::size_of::<Renderquelle>() as u64
            + self
                .quellen
                .iter()
                .map(|q| q.fassung.bytes() + q.source_id.as_ref().map_or(0, |s| s.len()) as u64)
                .sum::<u64>()
            + self.kontext.as_ref().map_or(0, |k| {
                std::mem::size_of::<Renderkontext>() as u64
                    + k.projekt.len() as u64
                    + k.revision.len() as u64
                    + k.spur_id.as_ref().map_or(0, |s| s.len()) as u64
                    + k.datei.as_ref().map_or(0, |p| p.as_os_str().len() * 2) as u64
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn renderfassung_erhaelt_alle_bits_und_vergleicht_den_vollhash() {
        let f = Dateifassung {
            kanonischer_pfad: std::env::temp_dir().join("fassung.wav"),
            laenge: u64::MAX,
            geaendert_ns: i128::MAX,
            aenderungszeit: Some(i64::MAX),
            inhaltsprobe: u128::MAX,
            inhaltshash: Some(u128::MAX - 1),
        };
        let r = Renderfassung::aus(&f);
        let zurueck: Renderfassung =
            serde_json::from_str(&serde_json::to_string(&r).unwrap()).unwrap();
        assert!(f.dieselbe_generation(&zurueck.lesen().unwrap()));
        let mut fremd = zurueck.lesen().unwrap();
        fremd.inhaltshash = Some(1);
        assert!(!f.dieselbe_generation(&fremd));
    }
    #[test]
    fn eine_renderherkunft_vermischt_keine_fassungen() {
        let f = Dateifassung {
            kanonischer_pfad: std::env::temp_dir().join("fassung.wav"),
            laenge: 1,
            geaendert_ns: 2,
            aenderungszeit: None,
            inhaltsprobe: 3,
            inhaltshash: Some(4),
        };
        let a = Renderquelle::aus(Some("quelle".into()), &f);
        let mut h = Renderherkunft::default();
        h.aufnehmen(a.clone()).unwrap();
        h.aufnehmen(a).unwrap();
        assert_eq!(h.quellen.len(), 1);
        let mut b = f;
        b.inhaltshash = Some(5);
        assert!(
            h.aufnehmen(Renderquelle::aus(Some("quelle".into()), &b))
                .is_err()
        );
        h.v = 2;
        assert!(h.pruefen().is_err());
    }
}
