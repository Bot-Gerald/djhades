//! Lokale Warpanker: eine monotone Zeitabbildung und ein fortlaufender Stereo-WSOLA-Lauf.
//! Der vollständige Kontext bleibt bei einer Clipteilung erhalten; beide Teile teilen den Cacheeintrag.

use super::{ABWEICHUNG_MAX, RUNDUNGSLUFT, dehnung_sauber};
use crate::decode::TrackPuffer;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LokalerMarker {
    pub id: String,
    pub quelle_s: f64,
    /// Relativ zum sichtbaren Clip, in Takten.
    pub takt: f64,
}

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WarpPunkt {
    pub quelle_s: f64,
    pub takt: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct WarpKontext {
    /// None ist das historische Format und wird an der konkreten Projektuhr exakt invertiert.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phase_takt: Option<f64>,
    pub punkte: Vec<WarpPunkt>,
}

impl WarpKontext {
    /// Strukturprüfung ohne ein geratenes Projekttempo; erst der konkrete Instanzmapper prüft Dehnungsgrenzen.
    pub fn pruefe_struktur(&self) -> Result<(), String> {
        if !(2..=258).contains(&self.punkte.len()) {
            return Err("Warpkontext braucht zwei bis 258 Punkte".into());
        }
        if self.phase_takt.is_some_and(|p| !p.is_finite() || p < 0.0) {
            return Err("Warpkontext braucht eine endliche nichtnegative Zielphase".into());
        }
        if self.punkte[0].takt != 0.0 {
            return Err("Warpkontext beginnt bei Takt 0".into());
        }
        let mut vorher: Option<WarpPunkt> = None;
        for p in &self.punkte {
            if !p.quelle_s.is_finite() || p.quelle_s < 0.0 || !p.takt.is_finite() || p.takt < 0.0 {
                return Err("Warpkontext braucht endliche nichtnegative Achsen".into());
            }
            if vorher.is_some_and(|v| p.quelle_s <= v.quelle_s || p.takt <= v.takt) {
                return Err("Warpkontext muss in beiden Achsen streng steigen".into());
            }
            vorher = Some(*p);
        }
        if self
            .phase_takt
            .is_some_and(|p| p > self.punkte[self.punkte.len() - 1].takt)
        {
            return Err("Warpkontextphase liegt hinter dem vollständigen Mappingbereich".into());
        }
        Ok(())
    }

    /// Uhrursprung des ganzen Mappers. Die gespeicherte Zielphase überlebt Split und Kopftrim.
    /// Im Altformat invertiert die positive Projektuhr eine gewichtete Summe der Ankerzeiten;
    /// Quelle→Takt ist bei einem Tempowechsel innerhalb eines Segments ausdrücklich nicht linear.
    pub fn uhrursprung_takt(
        &self,
        clip_start_takt: f64,
        source_start_s: f64,
        mut sekunden_at_takt: impl FnMut(f64) -> Result<f64, String>,
    ) -> Result<f64, String> {
        self.pruefe_struktur()?;
        self.takt_an_quelle(source_start_s)?; // Nur Quellgrenzen, keine Uhrinferenz.
        if !clip_start_takt.is_finite() {
            return Err("Clipanfang für Warp ist nicht endlich".into());
        }
        if let Some(phase) = self.phase_takt {
            return Ok(clip_start_takt - phase);
        }
        let erster = self.punkte[0];
        let letzter = self.punkte[self.punkte.len() - 1];
        if source_start_s == erster.quelle_s {
            return Ok(clip_start_takt);
        }
        if source_start_s == letzter.quelle_s {
            return Ok(clip_start_takt - letzter.takt);
        }
        let i = self
            .punkte
            .partition_point(|p| p.quelle_s <= source_start_s);
        let links = self.punkte[i - 1];
        let rechts = self.punkte[i];
        let anteil = (source_start_s - links.quelle_s) / (rechts.quelle_s - links.quelle_s);
        let ziel = sekunden_at_takt(clip_start_takt)?;
        if !ziel.is_finite() {
            return Err("Projektuhr für Warp ist nicht endlich".into());
        }
        let mut von = clip_start_takt - rechts.takt;
        let mut bis = clip_start_takt - links.takt;
        for _ in 0..96 {
            let mitte = von * 0.5 + bis * 0.5;
            let l = sekunden_at_takt(mitte + links.takt)?;
            let r = sekunden_at_takt(mitte + rechts.takt)?;
            let wert = l * (1.0 - anteil) + r * anteil;
            if !wert.is_finite() || r < l {
                return Err("Projektuhr für Warp ist nicht monoton".into());
            }
            if wert == ziel {
                return Ok(mitte);
            }
            if wert < ziel {
                von = mitte;
            } else {
                bis = mitte;
            }
        }
        Ok(von * 0.5 + bis * 0.5)
    }

    /// Position auf der Markerachse; für die tatsächliche Projektuhr dient uhrursprung_takt.
    pub fn takt_an_quelle(&self, quelle_s: f64) -> Result<f64, String> {
        self.pruefe_struktur()?;
        if self.punkte.len() < 2 || !quelle_s.is_finite() {
            return Err("Warpkontext ist ungültig".into());
        }
        let erster = self.punkte[0];
        let letzter = self.punkte[self.punkte.len() - 1];
        if quelle_s < erster.quelle_s || quelle_s > letzter.quelle_s {
            return Err("Der Teilclip beginnt außerhalb seines vollständigen Warpkontexts".into());
        }
        if quelle_s == letzter.quelle_s {
            return Ok(letzter.takt);
        }
        let i = self.punkte.partition_point(|p| p.quelle_s <= quelle_s);
        let links = self.punkte[i - 1];
        let rechts = self.punkte[i];
        let span = rechts.quelle_s - links.quelle_s;
        if span <= 0.0 {
            return Err("Warpkontext ist nicht monoton".into());
        }
        Ok(links.takt + (quelle_s - links.quelle_s) / span * (rechts.takt - links.takt))
    }
}

/// Ausschließlich nach Prüfung gebaut. Zeitwerte zählen Sekunden der gewarpten Gesamtquelle.
#[derive(Debug, Clone, PartialEq)]
pub struct WarpAbbildung {
    punkte: Vec<(f64, f64)>,
    basis: f64,
}

impl WarpAbbildung {
    pub fn neu(kontext: &WarpKontext, tempo: f64, dehnung: f64) -> Result<Self, String> {
        if !tempo.is_finite() || tempo <= 0.0 || !(2..=258).contains(&kontext.punkte.len()) {
            return Err("Lokaler Warp braucht ein gültiges Tempo und zwei bis 258 Anker".into());
        }
        Self::neu_mit_zeiten(kontext, dehnung, |takt| Ok(takt * 240.0 / tempo))
    }

    pub fn neu_mit_zeiten(
        kontext: &WarpKontext,
        dehnung: f64,
        mut zeit: impl FnMut(f64) -> Result<f64, String>,
    ) -> Result<Self, String> {
        if !(2..=258).contains(&kontext.punkte.len()) {
            return Err("Lokaler Warp braucht zwei bis 258 Anker".into());
        }
        kontext.pruefe_struktur()?;
        let basis = dehnung_sauber(dehnung);
        let erster = kontext.punkte[0];
        if erster.takt != 0.0 || !erster.quelle_s.is_finite() || erster.quelle_s < 0.0 {
            return Err("Der erste Warpanker beginnt bei Takt 0 einer Originalquelle".into());
        }
        let aus_anfang = erster.quelle_s * basis;
        let mut punkte = Vec::with_capacity(kontext.punkte.len());
        for p in &kontext.punkte {
            let aus = aus_anfang + zeit(p.takt)?;
            if !p.quelle_s.is_finite() || p.quelle_s < 0.0 || !aus.is_finite() || p.takt < 0.0 {
                return Err(
                    "Warpanker brauchen endliche, nichtnegative Quell- und Projektzeiten".into(),
                );
            }
            if let Some(&(quelle_vorher, aus_vorher)) = punkte.last() {
                if p.quelle_s <= quelle_vorher || aus <= aus_vorher {
                    return Err(
                        "Warpanker müssen in Quellzeit und Projektzeit streng steigen".into(),
                    );
                }
                let ratio: f64 = (aus - aus_vorher) / (p.quelle_s - quelle_vorher);
                if !ratio.is_finite() || (ratio - 1.0).abs() > ABWEICHUNG_MAX + RUNDUNGSLUFT {
                    return Err(
                        "Ein lokales Warpintervall überschreitet die unterstützten ±8 %".into(),
                    );
                }
            }
            punkte.push((p.quelle_s, aus));
        }
        Ok(Self { punkte, basis })
    }

    /// Die beiden Achsen werden im selben Segment invertiert; außerhalb bleibt die Grunddehnung.
    pub fn quellzeit(&self, ausgabe_s: f64) -> f64 {
        self.abbilden(ausgabe_s, true)
    }

    pub fn ausgabezeit(&self, quelle_s: f64) -> f64 {
        self.abbilden(quelle_s, false)
    }

    fn abbilden(&self, x: f64, rueckwaerts: bool) -> f64 {
        if !x.is_finite() {
            return f64::NAN;
        }
        let achsen = |p: (f64, f64)| if rueckwaerts { (p.1, p.0) } else { p };
        let (anfang_x, anfang_y) = achsen(self.punkte[0]);
        let (ende_x, ende_y) = achsen(self.punkte[self.punkte.len() - 1]);
        let aussen = if rueckwaerts {
            1.0 / self.basis
        } else {
            self.basis
        };
        if x <= anfang_x {
            return anfang_y + (x - anfang_x) * aussen;
        }
        if x >= ende_x {
            return ende_y + (x - ende_x) * aussen;
        }
        let i = self.punkte.partition_point(|p| achsen(*p).0 <= x);
        let (links_x, links_y) = achsen(self.punkte[i - 1]);
        let (rechts_x, rechts_y) = achsen(self.punkte[i]);
        links_y + (x - links_x) / (rechts_x - links_x) * (rechts_y - links_y)
    }

    pub fn ist_identisch(&self) -> bool {
        self.basis == 1.0 && self.punkte.iter().all(|&(q, a)| q == a)
    }

    pub fn pruefe_quelle(&self, frames: u64, rate: u32) -> Result<(), String> {
        if rate == 0
            || self.punkte[self.punkte.len() - 1].0 > frames as f64 / f64::from(rate) + 1e-10
        {
            return Err("Warpanker liegt hinter dem Ende der Originalquelle".into());
        }
        Ok(())
    }

    pub fn ziel_frames(&self, frames: u64, rate: u32) -> Result<u64, String> {
        self.pruefe_quelle(frames, rate)?;
        let n = (self.ausgabezeit(frames as f64 / f64::from(rate)) * f64::from(rate)).round();
        if !n.is_finite() || n < 0.0 || n >= u64::MAX as f64 {
            return Err("Lokaler Warp überschreitet das zulässige Längenformat".into());
        }
        Ok(n as u64)
    }

    /// Numerische Zeitabbildung, nicht Markerkennung: Teilstücke teilen den vollständigen Kontext.
    pub fn parameter_digest(&self) -> u64 {
        let mut digest = 0xcbf2_9ce4_8422_2325u64;
        for n in std::iter::once(self.basis).chain(self.punkte.iter().flat_map(|&(q, a)| [q, a])) {
            for b in n.to_bits().to_le_bytes() {
                digest = (digest ^ u64::from(b)).wrapping_mul(0x100_0000_01b3);
            }
        }
        digest
    }
}

pub fn quellstart(quelle_s: f64, dehnung: f64, lokal: Option<&WarpAbbildung>) -> f64 {
    lokal.map_or_else(
        || super::quelle_start(quelle_s, dehnung),
        |m| m.ausgabezeit(quelle_s),
    )
}

pub fn quellschluessel(dehnung: f64, lokal: Option<&WarpAbbildung>) -> u64 {
    lokal.map_or_else(
        || super::schluessel(dehnung),
        WarpAbbildung::parameter_digest,
    )
}

/// Ein einziger Stereo-Suchversatz und ein einziger Zustand über alle Marker hinweg.
/// Der absolute Sollzeiger wird je neuem WSOLA-Block aus dem Mapper gestellt; Segmentfehler addieren sich nicht.
pub fn dehne_lokal_mit_abbruch(
    quelle: &TrackPuffer,
    map: &WarpAbbildung,
    mut soll_abbrechen: impl FnMut() -> bool,
) -> Result<TrackPuffer, String> {
    if soll_abbrechen() {
        return Err("Lokaler Warp abgebrochen".into());
    }
    let frames = map.ziel_frames(quelle.frames() as u64, quelle.abtastrate())?;
    let frames = usize::try_from(frames).map_err(|_| "Lokaler Warp ist zu groß")?;
    let samples = frames.checked_mul(2).ok_or("Lokaler Warp ist zu groß")?;
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(samples)
        .map_err(|_| "Lokaler Warp passt nicht in den Arbeitsspeicher")?;
    let identisch = map.ist_identisch();
    let mut w = crate::audio::dsp::Wsola::neu();
    let rate = f64::from(quelle.abtastrate());
    let mut input = 0usize;
    for n in 0..frames {
        if n % 256 == 0 && soll_abbrechen() {
            return Err("Lokaler Warp abgebrochen".into());
        }
        if identisch {
            let (l, r) = quelle.frame(n);
            pcm.extend_from_slice(&[l, r]);
            continue;
        }
        if w.an_blockanfang() {
            w.naechster_block_bei(map.quellzeit(n as f64 / rate) * rate);
        }
        loop {
            let fehlt = w.braucht();
            if fehlt == 0 {
                break;
            }
            for k in 0..fehlt {
                if k % 256 == 0 && soll_abbrechen() {
                    return Err("Lokaler Warp abgebrochen".into());
                }
                let (l, r) = quelle.frame(input);
                w.schiebe(l, r);
                input += 1;
            }
        }
        let (l, r) = w.hole();
        pcm.extend_from_slice(&[l, r]);
    }
    if soll_abbrechen() {
        return Err("Lokaler Warp abgebrochen".into());
    }
    Ok(TrackPuffer::aus_samples(
        pcm.into_boxed_slice(),
        2,
        quelle.abtastrate(),
        frames,
    ))
}

/// Auch der Produktionsplan bildet Gruppen-Kopfschnitte durch genau denselben Klangmapper ab.
/// Ohne gespeicherten Vollkontext kommen feste Grenzen plus die kanonischen lokalen Marker hinein.
#[cfg(test)]
pub fn aus_kanonisch(
    warp: &crate::projekt::Warp,
    quelle_start_s: f64,
    quelle_laenge_s: f64,
    laenge: crate::projekt::MusicalTime,
    tempo: f64,
) -> Result<Option<WarpAbbildung>, String> {
    aus_kanonisch_mit_zeiten(warp, quelle_start_s, quelle_laenge_s, laenge, |takt| {
        Ok(takt * 240.0 / tempo)
    })
}

pub fn aus_kanonisch_mit_zeiten(
    warp: &crate::projekt::Warp,
    quelle_start_s: f64,
    quelle_laenge_s: f64,
    laenge: crate::projekt::MusicalTime,
    zeit: impl FnMut(f64) -> Result<f64, String>,
) -> Result<Option<WarpAbbildung>, String> {
    if !warp.enabled || (warp.context.is_none() && warp.markers.is_empty()) {
        return Ok(None);
    }
    if let Some(kontext) = &warp.context {
        return WarpAbbildung::neu_mit_zeiten(kontext, warp.ratio, zeit).map(Some);
    }
    let laenge_takte = laenge.quarters() / 4.0;
    let ende = quelle_start_s + quelle_laenge_s;
    let mut punkte = vec![WarpPunkt {
        quelle_s: quelle_start_s,
        takt: 0.0,
    }];
    for m in &warp.markers {
        let takt = m.position.quarters() / 4.0;
        if (m.source.0 == quelle_start_s && takt == 0.0)
            || (m.source.0 == ende && takt == laenge_takte)
        {
            continue;
        }
        punkte.push(WarpPunkt {
            quelle_s: m.source.0,
            takt,
        });
    }
    punkte.push(WarpPunkt {
        quelle_s: ende,
        takt: laenge_takte,
    });
    WarpAbbildung::neu_mit_zeiten(
        &WarpKontext {
            punkte,
            phase_takt: None,
        },
        warp.ratio,
        zeit,
    )
    .map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kontext() -> WarpKontext {
        WarpKontext {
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
        }
    }

    #[test]
    fn zielphase_weist_nan_negative_und_fremde_mappingbereiche_ab() {
        for phase in [f64::NAN, f64::INFINITY, -0.1, 2.0] {
            let mut k = kontext();
            k.phase_takt = Some(phase);
            assert!(k.pruefe_struktur().is_err());
            assert!(k.uhrursprung_takt(0.5, 1.0, |t| Ok(t * 2.0)).is_err());
        }
        let mut k = kontext();
        k.phase_takt = Some(0.525);
        assert_eq!(
            k.uhrursprung_takt(1.0, 1.0, |t| Ok(t * 2.0)).unwrap(),
            0.475
        );
    }

    #[test]
    fn monotone_marker_treffen_beide_achsen_ohne_drift_und_wehren_invertierung_ab() {
        let k = kontext();
        let m = WarpAbbildung::neu(&k, 120.0, 1.0).unwrap();
        for p in &k.punkte {
            assert!((m.ausgabezeit(p.quelle_s) - p.takt * 2.0).abs() < 1e-12);
            assert!((m.quellzeit(p.takt * 2.0) - p.quelle_s).abs() < 1e-12);
        }
        assert_eq!(m.ziel_frames(96_000, 48_000).unwrap(), 96_000);
        for q in 0..10_000 {
            let x = q as f64 / 5_000.0;
            assert!((m.quellzeit(m.ausgabezeit(x)) - x).abs() < 1e-12);
        }
        let mut kaputt = k.clone();
        kaputt.punkte[1].quelle_s = 0.0;
        assert!(
            WarpAbbildung::neu(&kaputt, 120.0, 1.0)
                .unwrap_err()
                .contains("steigen")
        );
        kaputt = k.clone();
        kaputt.punkte[1].takt = 1.1;
        assert!(WarpAbbildung::neu(&kaputt, 120.0, 1.0).is_err());
        kaputt = k.clone();
        kaputt.punkte[1].takt = 0.6;
        assert!(
            WarpAbbildung::neu(&kaputt, 120.0, 1.0)
                .unwrap_err()
                .contains("8")
        );
        assert!(m.pruefe_quelle(95_999, 48_000).is_err());
        assert!(m.quellzeit(f64::NAN).is_nan());
    }

    #[test]
    fn stereo_transient_folgt_lokalem_marker_und_abbruch_bleibt_wirksam() {
        let mut pcm = vec![0.0; 96_000 * 2];
        for n in 47_900..48_100usize {
            let x = (1.0 - ((n as f32 - 48_000.0) / 100.0).abs()).max(0.0);
            pcm[n * 2] = x;
            pcm[n * 2 + 1] = -0.5 * x;
        }
        let roh = TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, 48_000, 96_000);
        let m = WarpAbbildung::neu(&kontext(), 120.0, 1.0).unwrap();
        let neu = dehne_lokal_mit_abbruch(&roh, &m, || false).unwrap();
        let mut energie = 0.0;
        let mut moment = 0.0;
        for n in 0..neu.frames() {
            let (l, r) = neu.frame(n);
            assert_eq!(r, -0.5 * l, "ein gemeinsamer Suchversatz für Stereo");
            let e = f64::from(l) * f64::from(l);
            energie += e;
            moment += n as f64 * e;
        }
        assert!(
            energie > 1.0,
            "Transient muss in der echten WSOLA-Ausgabe vorhanden sein"
        );
        let schwerpunkt = moment / energie;
        assert!(
            (schwerpunkt - 50_400.0).abs() < 1_600.0,
            "WSOLA-Fenster/Suchtoleranz: Transient bei {schwerpunkt}, Marker bei 50400"
        );
        assert!(
            (schwerpunkt - 48_000.0).abs() > 500.0,
            "Kontrolle: der lokale Marker muss etwas ändern"
        );
        let mut abfragen = 0;
        assert!(
            dehne_lokal_mit_abbruch(&roh, &m, || {
                abfragen += 1;
                abfragen > 2
            })
            .unwrap_err()
            .contains("abgebrochen")
        );
    }
    #[test]
    fn roher_kontext_wehrt_defekte_achsen_vor_partition_und_index_ab() {
        for punkte in [
            vec![],
            vec![WarpPunkt {
                quelle_s: 0.0,
                takt: 0.0,
            }],
            vec![
                WarpPunkt {
                    quelle_s: f64::NAN,
                    takt: 0.0,
                },
                WarpPunkt {
                    quelle_s: 1.0,
                    takt: 1.0,
                },
            ],
            vec![
                WarpPunkt {
                    quelle_s: 1.0,
                    takt: 0.0,
                },
                WarpPunkt {
                    quelle_s: 0.0,
                    takt: 1.0,
                },
            ],
            vec![
                WarpPunkt {
                    quelle_s: 0.0,
                    takt: 0.0,
                },
                WarpPunkt {
                    quelle_s: 1.0,
                    takt: f64::INFINITY,
                },
            ],
            vec![
                WarpPunkt {
                    quelle_s: 0.0,
                    takt: 0.0,
                },
                WarpPunkt {
                    quelle_s: 1.0,
                    takt: 0.0,
                },
            ],
        ] {
            let k = WarpKontext {
                punkte,
                phase_takt: None,
            };
            assert!(
                k.takt_an_quelle(0.5).is_err(),
                "defekter Rohkontext muss Fehler liefern, ohne Panic"
            );
            assert!(WarpAbbildung::neu(&k, 120.0, 1.0).is_err());
        }
    }
}
