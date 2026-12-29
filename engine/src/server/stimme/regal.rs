//! Untersuchte Stimmen griffbereit.
//!
//! Analyse-Pfad. Eine Hörprobe liest und untersucht das Original nur beim ersten Mal, danach singt sie aus dem Vorrat.
//! Er liegt als Ergebnis im Cache des Haushalts und zählt dort wie jedes andere; das Regal hält nur fest, was gerade
//! gebraucht wird: höchstens zwei Stücke, jedes bis fünf Minuten nach dem letzten Griff. Die Quelldatei hält niemand.

use std::hash::{Hash as _, Hasher as _};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use super::{AppState, Fnv, PROBE_FRAMES_MAX, Umriss, lies_stereo, umriss};
use crate::analyze::stimme::Vorrat;
use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
use crate::ressourcen::quellanker::Quellenhaltung;
use crate::ressourcen::spektrogramm::{Materialherkunft, Materialwahl};
use crate::ressourcen::wellenfenster::Fensterfehler;
use crate::ressourcen::{Bedarf, Jobklasse, RessourcenLeihe, Ressourcenart, Ressourcenschluessel};

/// Das gehörte Stück und das vorige: Wer die Hörstelle hin und her setzt, wartet nicht.
const STUECKE: usize = 2;
const RUHE: Duration = Duration::from_secs(300);
/// Acht Sekunden bei 48 kHz sind gut sieben Megabyte, bei 192 kHz unter dreißig.
const BYTES_MAX: u64 = 32 * 1024 * 1024;
/// Das Untersuchen selbst: Mono, Marken, Luft und Bandhüllen daneben.
const ARBEIT_BYTES: u64 = 96 * 1024 * 1024;
/// Steigt, wenn das Untersuchen anders rechnet.
const VERFAHREN: u32 = 1;

/// Ein untersuchtes Stück und woher es stammt.
pub(super) struct Stueck {
    pub vorrat: Vorrat,
    pub herkunft: Materialherkunft,
}

struct Platz {
    leihe: RessourcenLeihe<Stueck>,
    zuletzt: Instant,
}

#[derive(Default)]
struct Stand {
    plaetze: Vec<Platz>,
    /// Ob schon jemand auf die Uhr sieht.
    bewacht: bool,
}

pub(super) struct Regal(Mutex<Stand>);

pub(super) static REGAL: Regal = Regal::neu();

impl Regal {
    const fn neu() -> Self {
        Self(Mutex::new(Stand {
            plaetze: Vec::new(),
            bewacht: false,
        }))
    }

    fn stand(&self) -> MutexGuard<'_, Stand> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Stellt ein Stück nach vorn und gibt heraus, was dafür geht.
    fn halte(
        &self,
        leihe: RessourcenLeihe<Stueck>,
        jetzt: Instant,
    ) -> Vec<RessourcenLeihe<Stueck>> {
        let plaetze = &mut self.stand().plaetze;
        plaetze.retain(|p| p.leihe.schluessel() != leihe.schluessel());
        plaetze.push(Platz {
            leihe,
            zuletzt: jetzt,
        });
        let zu_viel = plaetze.len().saturating_sub(STUECKE);
        plaetze.drain(..zu_viel).map(|p| p.leihe).collect()
    }

    /// Gibt heraus, was fünf Minuten niemand gebraucht hat, und sagt, wann wieder nachzusehen ist.
    fn raeume(&self, jetzt: Instant) -> (Vec<RessourcenLeihe<Stueck>>, Option<Duration>) {
        let mut stand = self.stand();
        let alter = |p: &Platz| jetzt.saturating_duration_since(p.zuletzt);
        let weg = (stand.plaetze)
            .extract_if(.., |p| alter(p) >= RUHE)
            .map(|p| p.leihe)
            .collect();
        let naechster = stand.plaetze.iter().map(|p| RUHE - alter(p)).min();
        stand.bewacht = naechster.is_some();
        (weg, naechster)
    }

    fn steht(&self, leihe: &RessourcenLeihe<Stueck>) -> bool {
        (self.stand().plaetze.iter()).any(|p| p.leihe.schluessel() == leihe.schluessel())
    }

    /// Sieht nach, solange etwas liegt. Ein Wächter reicht für alle Stücke.
    fn bewache(&'static self, state: &Arc<AppState>) {
        if std::mem::replace(&mut self.stand().bewacht, true) {
            return;
        }
        let schwach = Arc::downgrade(state);
        tokio::spawn(async move {
            loop {
                let (weg, naechster) = self.raeume(Instant::now());
                if let Some(state) = schwach.upgrade() {
                    loslassen(state.ressourcen(), weg);
                }
                let Some(dauer) = naechster else { break };
                tokio::time::sleep(dauer).await;
            }
        });
    }
}

/// Der Cache behielte ein losgelassenes Ergebnis, bis jemand den Platz braucht; diese hier gehen gleich. Singt noch jemand
/// daraus, bleibt es stehen, und [`zurueck`] nimmt es danach mit.
fn loslassen(broker: &Laufzeitbroker, weg: impl IntoIterator<Item = RessourcenLeihe<Stueck>>) {
    for leihe in weg {
        let schluessel = leihe.schluessel().clone();
        drop(leihe);
        broker.haushalt().cache().vergessen(&schluessel);
    }
}

/// Wer fertig gesungen hat, gibt sein Stück zurück.
pub(super) fn zurueck(state: &AppState, leihe: RessourcenLeihe<Stueck>) {
    if !REGAL.steht(&leihe) {
        loslassen(state.ressourcen(), [leihe]);
    }
}

/// Das untersuchte Stück: aus dem Regal, sonst gerechnet. Wer denselben Ausschnitt gleichzeitig will, wartet auf dieselbe
/// Rechnung; ein überholter Dreh bricht sie darum nicht ab, der nächste braucht sie ja.
pub(super) async fn hole(
    state: &Arc<AppState>,
    haltung: &Quellenhaltung,
    material: Materialwahl,
    klasse: Jobklasse,
) -> Result<RessourcenLeihe<Stueck>, String> {
    let quelle = haltung.clone();
    let leihe = state
        .ressourcen()
        .anfordern(
            Bedarf {
                klasse,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: ARBEIT_BYTES,
                bytes_ergebnis_max: BYTES_MAX,
                ergebnis: Some(schluessel(haltung, material)?),
                absicht: None,
            },
            move |schein| untersuche(&quelle, material, &mut || schein.soll_abbrechen()),
        )
        .await
        .map_err(|e| e.to_string())?;
    loslassen(
        state.ressourcen(),
        REGAL.halte(leihe.clone(), Instant::now()),
    );
    REGAL.bewache(state);
    Ok(leihe)
}

fn schluessel(
    haltung: &Quellenhaltung,
    material: Materialwahl,
) -> Result<Ressourcenschluessel, String> {
    let quelle = haltung
        .fassung()
        .quellschluessel(super::super::wellen::WELLEN_DECODER_REVISION)
        .map_err(|e| e.to_string())?;
    let mut h = Fnv::default();
    "stimme".hash(&mut h);
    material.von_s.unwrap_or(0.0).to_bits().hash(&mut h);
    material.bis_s.unwrap_or(-1.0).to_bits().hash(&mut h);
    Ok(Ressourcenschluessel {
        quelle,
        art: Ressourcenart::Analyse,
        verfahrens_revision: VERFAHREN,
        parameter_digest: h.finish(),
    })
}

fn untersuche(
    quelle: &Quellenhaltung,
    material: Materialwahl,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Erzeugt<Stueck>, Fensterfehler> {
    let Umriss {
        abtastrate,
        von,
        frames,
        herkunft,
    } = umriss(quelle, material, PROBE_FRAMES_MAX)?;
    let pcm = lies_stereo(quelle, von, frames, abbruch)?;
    if pcm.len() as u64 != frames * 2 {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    let vorrat = Vorrat::neu(pcm, abtastrate, &mut |_| !abbruch())?;
    let bytes = vorrat.bytes();
    Ok(Erzeugt::neu(Stueck { vorrat, herkunft }, bytes))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ressourcen::Quellschluessel;

    async fn stueck(broker: &Laufzeitbroker, nr: u64) -> RessourcenLeihe<Stueck> {
        let bedarf = Bedarf {
            klasse: Jobklasse::Analyse,
            cpu_einheiten: 1,
            io_einheiten: 0,
            bytes_spitze: 1024 * 1024,
            bytes_ergebnis_max: 1024 * 1024,
            ergebnis: Some(Ressourcenschluessel {
                quelle: Quellschluessel {
                    algorithmus: "test".into(),
                    fingerprint: format!("stimme-{nr}"),
                    decoder_revision: 1,
                },
                art: Ressourcenart::Analyse,
                verfahrens_revision: 1,
                parameter_digest: nr,
            }),
            absicht: None,
        };
        broker
            .anfordern(bedarf, |_| {
                let vorrat = Vorrat::neu(vec![0.0; 9_600], 48_000, &mut |_| true)
                    .map_err(|_| "abgebrochen")?;
                let herkunft = Materialherkunft {
                    original_pfad: "a.wav".into(),
                    quellen_fassung: None,
                    abtastrate: 48_000,
                    von_frame: 0,
                    bis_frame: 4_800,
                    von_s: 0.0,
                    bis_s: 0.1,
                    datei_s: None,
                    bereich_max_s: 1.0,
                    weiter_ab_s: None,
                    vollstaendig: true,
                };
                let bytes = vorrat.bytes();
                Ok::<_, &str>(Erzeugt::neu(Stueck { vorrat, herkunft }, bytes))
            })
            .await
            .unwrap()
    }

    /// Zwei Stücke bleiben, das älteste geht, und nach fünf Minuten ist auch der Haushalt leer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn das_regal_haelt_zwei_stuecke_und_wird_nach_fuenf_minuten_leer() {
        let (broker, regal) = (Laufzeitbroker::speicherschonend(), Regal::neu());
        let start = Instant::now();
        let s = |x: u64| start + Duration::from_secs(x);
        loslassen(&broker, regal.halte(stueck(&broker, 1).await, s(0)));
        loslassen(&broker, regal.halte(stueck(&broker, 2).await, s(10)));
        // Noch einmal gegriffen: Das erste Stück steht wieder vorn, es geht also das zweite.
        loslassen(&broker, regal.halte(stueck(&broker, 1).await, s(20)));
        assert_eq!(broker.cachebilanz().eintraege, 2);
        loslassen(&broker, regal.halte(stueck(&broker, 3).await, s(30)));
        let da: Vec<u64> = (regal.stand().plaetze.iter())
            .map(|p| p.leihe.schluessel().parameter_digest)
            .collect();
        assert_eq!(da, [1, 3]);
        let bilanz = broker.cachebilanz();
        assert_eq!((bilanz.eintraege, bilanz.gepinnt), (2, 2));
        assert!(bilanz.bytes > 0);

        let (weg, naechster) = regal.raeume(s(319));
        assert!(weg.is_empty());
        assert_eq!(naechster, Some(Duration::from_secs(1)));
        let (weg, naechster) = regal.raeume(s(320));
        assert_eq!((weg.len(), naechster), (1, Some(Duration::from_secs(10))));
        loslassen(&broker, weg);
        let (weg, naechster) = regal.raeume(s(330));
        assert_eq!((weg.len(), naechster), (1, None));
        loslassen(&broker, weg);
        let bilanz = broker.cachebilanz();
        assert_eq!((bilanz.eintraege, bilanz.bytes), (0, 0));
    }
}
