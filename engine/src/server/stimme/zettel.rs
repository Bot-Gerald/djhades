//! Der Zettel neben einer geformten Stimme. So öffnet das Fenster sie wieder genau so, auch in einem anderen Browser oder
//! am anderen Rechner.
//!
//! Analysepfad. Lässt er sich nicht schreiben, ist die Stimme trotzdem fertig; es steht im Log. Nennt er eine
//! abgeleitete Datei als Original, bleibt sie beim Aufräumen liegen: Jede `.json` im Datenordner zählt.

use std::io::Read as _;
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::analyze::stimme::Stimmwahl;
use crate::ressourcen::spektrogramm::Materialherkunft;

const ENDUNG: &str = ".stimme.json";
const FASSUNG: u32 = 1;
/// Mehr liest niemand aus einem Zettel, den ein anderes Programm dort abgelegt hat.
const BYTES_MAX: u64 = 64 * 1024;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Zettel {
    fassung: u32,
    wahl: Stimmwahl,
    #[serde(default)]
    tonart_frei: bool,
    original: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quellen_fassung: Option<String>,
    /// Der Bereich des Originals, aus dem die Datei gesungen ist.
    von_s: f64,
    bis_s: f64,
    /// Länge des Originals.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    datei_s: Option<f64>,
}

fn pfad(datei: &Path) -> PathBuf {
    let mut name = datei.as_os_str().to_owned();
    name.push(ENDUNG);
    PathBuf::from(name)
}

impl Zettel {
    pub(super) fn neu(wahl: &Stimmwahl, tonart_frei: bool, herkunft: &Materialherkunft) -> Self {
        Self {
            fassung: FASSUNG,
            wahl: wahl.sauber(),
            tonart_frei,
            original: herkunft.original_pfad.clone(),
            quellen_fassung: herkunft.quellen_fassung.clone(),
            von_s: herkunft.von_s,
            bis_s: herkunft.bis_s,
            datei_s: herkunft.datei_s,
        }
    }

    pub(super) fn original(&self) -> &str {
        &self.original
    }

    pub(super) fn lege_neben(&self, datei: &Path) {
        let ziel = pfad(datei);
        let geschrieben = serde_json::to_vec_pretty(self)
            .map_err(std::io::Error::other)
            .and_then(|text| std::fs::write(&ziel, text));
        if let Err(e) = geschrieben {
            tracing::warn!(pfad = %ziel.display(), fehler = %e, "Einstellung der Stimme nicht neben die Datei gelegt");
        }
    }

    /// Der Zettel neben `datei`; ohne ihn, zerrissen oder aus einer neueren Fassung: keiner.
    pub(super) fn lies_neben(datei: &Path) -> Option<Self> {
        let mut text = String::new();
        std::fs::File::open(pfad(datei))
            .ok()?
            .take(BYTES_MAX)
            .read_to_string(&mut text)
            .ok()?;
        let z: Self = serde_json::from_str(&text).ok()?;
        (z.fassung <= FASSUNG && !z.original.is_empty()).then_some(z)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testordner::Testordner;

    fn herkunft() -> Materialherkunft {
        Materialherkunft {
            original_pfad: r"C:\Gesang\lied.wav".into(),
            quellen_fassung: Some("probe:1:abc".into()),
            abtastrate: 48_000,
            von_frame: 96_000,
            bis_frame: 480_000,
            von_s: 2.0,
            bis_s: 10.0,
            datei_s: Some(30.0),
            bereich_max_s: 1_200.0,
            weiter_ab_s: None,
            vollstaendig: true,
        }
    }

    #[test]
    fn der_zettel_bringt_einstellung_und_original_wieder() {
        let o = Testordner::neu("stimmzettel");
        let datei = o.pfad().join("lied-stimme-0123456789abcdef.wav");
        let mut wahl = Stimmwahl {
            tonfang: 0.8,
            kehle: -3.5,
            grundton: Some(9),
            ..Default::default()
        };
        wahl.harmonien[1].stufen = 4;
        assert_eq!(Zettel::lies_neben(&datei), None);
        let z = Zettel::neu(&wahl, true, &herkunft());
        z.lege_neben(&datei);
        let da = Zettel::lies_neben(&datei).unwrap();
        assert_eq!(da, z);
        assert_eq!(da.wahl, wahl);
        let j = serde_json::to_value(&da).unwrap();
        assert_eq!(j["original"], r"C:\Gesang\lied.wav");
        assert_eq!((&j["vonS"], &j["dateiS"]), (&2.0.into(), &30.0.into()));
        assert_eq!(j["tonartFrei"], true);
    }

    /// Auch eine Einstellung mit allen Zügen, die sie tragen kann, passt auf den Zettel; ohne Züge nennt er keine.
    #[test]
    fn der_vollste_zettel_bleibt_lesbar() {
        let o = Testordner::neu("stimmzettel-voll");
        let datei = o.pfad().join("a.wav");
        let mut wahl = Stimmwahl::default();
        assert!(!serde_json::to_string(&wahl).unwrap().contains("zuege"));
        let zug = |i| crate::analyze::stimme::Zug {
            von_s: 1_000.123_4 + f64::from(i),
            bis_s: 1_000.876_5 + f64::from(i),
            toene: -11.37,
        };
        wahl.zuege = (0..600).map(zug).collect();
        Zettel::neu(&wahl, false, &herkunft()).lege_neben(&datei);
        let da = Zettel::lies_neben(&datei).unwrap().wahl;
        assert_eq!((da.zuege.len(), &da), (512, &wahl.sauber()));
    }

    #[test]
    fn ein_zerrissener_oder_neuerer_zettel_zaehlt_nicht() {
        let o = Testordner::neu("stimmzettel-fremd");
        let datei = o.pfad().join("a.wav");
        std::fs::write(pfad(&datei), "{\"fassung\": 1, \"wahl\": {").unwrap();
        assert_eq!(Zettel::lies_neben(&datei), None);
        let mut z = Zettel::neu(&Stimmwahl::default(), false, &herkunft());
        z.fassung = FASSUNG + 1;
        z.lege_neben(&datei);
        assert_eq!(Zettel::lies_neben(&datei), None);
    }
}
