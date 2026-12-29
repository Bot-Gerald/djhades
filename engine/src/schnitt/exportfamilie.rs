//! Master und ausdrücklich zugeordnete Formatableitungen.
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use super::endpruefung::Endpruefung;
use crate::ressourcen::renderherkunft::Renderherkunft;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FamilienDatei {
    pub rolle: String,
    pub pfad: PathBuf,
    pub abgeleitet_von: Option<String>,
    pub zuordnung: String,
    pub pruefung: Endpruefung,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Exportfamilie {
    pub schema: u8,
    pub revision: u32,
    pub musikalische_fassung: String,
    pub render_herkunft: Option<Renderherkunft>,
    pub dateien: Vec<FamilienDatei>,
}

pub fn manifest_pfad(master: &Path) -> PathBuf {
    let mut name = master.as_os_str().to_os_string();
    name.push(".familie.json");
    PathBuf::from(name)
}

impl Exportfamilie {
    pub fn neu(master: PathBuf, pruefung: Endpruefung, herkunft: Option<Renderherkunft>) -> Self {
        // Ohne Projektbezug bezeichnet der Masterinhalt diese eine musikalische Fassung.
        // Ableitungen behalten diese Kennung unabhängig von Format und Dateinamen.
        let musikalische_fassung = herkunft
            .as_ref()
            .and_then(|h| h.kontext.as_ref())
            .map(|k| format!("{}@{}:{}", k.projekt, k.revision, pruefung.inhalt))
            .unwrap_or_else(|| pruefung.inhalt.clone());
        Self {
            schema: 1,
            revision: 1,
            musikalische_fassung,
            render_herkunft: herkunft,
            dateien: vec![FamilienDatei {
                rolle: "masterWav".into(),
                pfad: master,
                abgeleitet_von: None,
                zuordnung: "Engine-Export".into(),
                pruefung,
            }],
        }
    }

    /// Eine Registrierung behauptet keine Audioidentität. Die externe Herkunft wird ausdrücklich benannt.
    pub fn registriere(
        &mut self,
        pfad: PathBuf,
        rolle: &str,
        pruefung: Endpruefung,
    ) -> Result<(), String> {
        let master = self.dateien.first().ok_or("Master fehlt im Manifest")?;
        if !pruefung.dekodiert || pruefung.frames == 0 || pruefung.abtastrate == 0 {
            return Err("Ableitung hat keine vollständige Endprüfung".into());
        }
        let mp3 = pfad
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
        if !matches!(rolle, "hoerMp3" | "uploadKopie") || (rolle == "hoerMp3" && !mp3) {
            return Err("Rolle oder Format passt nicht zur Ableitung".into());
        }
        // Verlustfreie Kopien: maximal ein Frame Rundung. Externe MP3: maximal 50 ms
        // für fehlende Gapless-Metadaten, als Toleranz im Protokoll offengelegt.
        let toleranz = if mp3 {
            0.05
        } else {
            1.0 / f64::from(pruefung.abtastrate)
        };
        if pruefung.kanaele != master.pruefung.kanaele
            || (pruefung.dauer_s() - master.pruefung.dauer_s()).abs() > toleranz + 1e-9
        {
            return Err("Ableitung hat eine andere Dauer oder Kanalzahl als der Master".into());
        }
        if self
            .dateien
            .iter()
            .any(|d| d.pfad == pfad || d.rolle == rolle)
        {
            return Err(
                "Pfad oder Rolle bereits registriert; vorhandene Ableitung bleibt erhalten".into(),
            );
        }
        if self.dateien.len() >= 3 {
            return Err("Familie ist vollständig".into());
        }
        let parent = master.pruefung.inhalt.clone();
        self.dateien.push(FamilienDatei {
            rolle: rolle.into(), pfad, abgeleitet_von: Some(parent),
            zuordnung: "extern erzeugt, ausdrücklich zugeordnet; musikalische Identität nicht automatisch geprüft".into(),
            pruefung,
        });
        self.revision = self
            .revision
            .checked_add(1)
            .ok_or("Manifestrevision erschöpft")?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn pruefung(rate: u32, frames: u64) -> Endpruefung {
        Endpruefung {
            bytes: 1234,
            frames,
            abtastrate: rate,
            kanaele: 2,
            inhalt: "master-inhalt".into(),
            sample_peak_dbfs: -6.0,
            true_peak_dbtp: -5.0,
            endstille_frames: 0,
            stille_schwelle_dbfs: -100,
            ganz_still: false,
            dekodiert: true,
            stereo: None,
        }
    }

    #[test]
    fn familie_formatwechsel_bleibt_dieselbe_musikalische_fassung() {
        let mut f = Exportfamilie::neu("master.wav".into(), pruefung(48_000, 96_000), None);
        let version = f.musikalische_fassung.clone();
        f.registriere("hoeren.mp3".into(), "hoerMp3", pruefung(44_100, 88_200))
            .unwrap();
        f.registriere(
            "upload.flac".into(),
            "uploadKopie",
            pruefung(96_000, 192_000),
        )
        .unwrap();
        assert_eq!(f.musikalische_fassung, version);
        assert_eq!(f.dateien.len(), 3);
        assert_eq!(f.revision, 3);
        for d in &f.dateien[1..] {
            assert_eq!(d.abgeleitet_von.as_deref(), Some("master-inhalt"));
            assert!(d.zuordnung.contains("extern"));
        }
    }

    #[test]
    fn familie_verweigert_verkuerzte_und_falsch_benannte_ableitungen() {
        let mut f = Exportfamilie::neu("master.wav".into(), pruefung(48_000, 96_000), None);
        for (pfad, rolle, mut p) in [
            ("kurz.mp3", "hoerMp3", pruefung(48_000, 48_000)),
            ("falsch.wav", "hoerMp3", pruefung(48_000, 96_000)),
            ("mono.flac", "uploadKopie", {
                let mut p = pruefung(48_000, 96_000);
                p.kanaele = 1;
                p
            }),
        ] {
            p.inhalt = "extern".into();
            assert!(f.registriere(pfad.into(), rolle, p).is_err());
            assert_eq!(f.revision, 1);
            assert_eq!(f.dateien.len(), 1);
        }
    }

    #[test]
    fn familie_mp3_delay_toleranz_ist_begrenzt_und_keine_neue_masterstufe() {
        let mut f = Exportfamilie::neu("master.wav".into(), pruefung(48_000, 96_000), None);
        assert!(
            f.registriere("zu-lang.mp3".into(), "hoerMp3", pruefung(48_000, 98_401))
                .is_err()
        );
        f.registriere("hoer.mp3".into(), "hoerMp3", pruefung(48_000, 96_960))
            .unwrap();
        let vorher = serde_json::to_string(&f).unwrap();
        assert!(
            f.registriere("zweite.mp3".into(), "hoerMp3", pruefung(48_000, 96_000))
                .is_err()
        );
        assert_eq!(serde_json::to_string(&f).unwrap(), vorher);
    }
}
