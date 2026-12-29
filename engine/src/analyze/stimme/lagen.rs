//! Alle Lagen singen gleichzeitig.
//!
//! Jede Lage singt in ihren eigenen Puffer, summiert wird danach immer in derselben Reihenfolge. Eine Fließkommasumme hängt
//! an ihrer Reihenfolge; so kommt Bit für Bit heraus, was nacheinander herauskäme, gleich wie viele Fäden mitsingen.

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

use super::kern::{BLOCK, Stimme, Stimmspur, Werkbank};
use super::vorrat::Vorrat;
use super::{Abgebrochen, Folge, Lage, Skala, Stimmwahl, linienschritt, traegerton};
use crate::ressourcen::broker::{setze_vorrang, vorrang};

/// So viele Frames singt jede Lage, bevor summiert wird. Eine Hörprobe passt hinein, und ein langer Abschnitt hält je Lage
/// nie mehr als vier Megabyte.
const STUECK: usize = 512 * 1024;
/// Alle so viele Frames wird Fortschritt gemeldet und auf Abbruch gesehen.
const MELDUNG: usize = BLOCK * 512;

pub(super) struct Buehne<'a> {
    pub vorrat: &'a Vorrat,
    /// Die Stimmspur des Vorrats, wo eine Hand Töne gezogen hat mit diesen.
    pub spur: &'a Stimmspur,
    pub wahl: &'a Stimmwahl,
    pub grundton: u8,
    pub skala: Skala,
}

/// Der Klang links und rechts und die Melodielinie der ersten Lage.
pub(super) struct Gesang {
    pub links: Vec<f32>,
    pub rechts: Vec<f32>,
    pub linie: Vec<f32>,
}

/// Eine Lage mitten im Stück.
struct Saenger<'a> {
    lage: &'a Lage,
    stimme: Stimme,
    werkbank: Box<Werkbank>,
    /// Nächster Frame der Aufnahme.
    p: usize,
    alt: f32,
    ton: f32,
    links: Vec<f32>,
    rechts: Vec<f32>,
    /// Nur die erste Lage schreibt mit.
    linie: Vec<f32>,
}

impl<'a> Saenger<'a> {
    fn neu(lage: &'a Lage, fs: f32, puffer: usize, linie: usize) -> Self {
        let mut stimme = Stimme::neu(fs, lage.saat);
        stimme.setze_versatz(lage.versatz);
        stimme.starte_mit(lage.ton.round().clamp(0.0, 127.0) as u8, 100, &lage.werte);
        Self {
            lage,
            stimme,
            werkbank: Box::new(Werkbank::LEER),
            p: 0,
            alt: 0.0,
            ton: 0.0,
            links: vec![0.0; puffer],
            rechts: vec![0.0; puffer],
            linie: vec![0.0; linie],
        }
    }

    /// Singt, bis die Ausgabeframes `von..bis` voll sind. Was der letzte Block darüber hinaus trägt, kommt beim nächsten Stück
    /// an den Anfang. `false` heißt abgebrochen.
    fn singe(
        &mut self,
        b: &Buehne,
        von: usize,
        bis: usize,
        melde: &mut dyn FnMut() -> bool,
    ) -> bool {
        let fs = b.vorrat.abtastrate as f32;
        let je_linie = linienschritt(b.vorrat.abtastrate);
        for x in [&mut self.links, &mut self.rechts] {
            let rest = x.len() - BLOCK;
            if von > 0 {
                x.copy_within(rest.., 0);
                x[BLOCK..].fill(0.0);
            }
        }
        while self.p < b.vorrat.frames() && self.p + self.lage.spaet < bis && !self.stimme.ruht() {
            if self.p.is_multiple_of(MELDUNG) && !melde() {
                return false;
            }
            if let Some(ton) = traegerton(
                self.lage,
                b.spur,
                b.wahl,
                b.grundton,
                b.skala,
                b.vorrat.mitte,
                self.p,
                fs,
                &mut self.alt,
            ) {
                self.ton = ton;
                self.stimme.gleite(ton);
            }
            let (l, r) = self
                .stimme
                .naechster_block(&mut self.werkbank, b.spur, &b.vorrat.tafeln);
            if let Some(z) = self.linie.get_mut(self.p / je_linie) {
                *z = if self.lage.folge == Folge::Keine {
                    self.werkbank.gesungen
                } else {
                    self.ton
                };
            }
            let q = self.p + self.lage.spaet - von;
            for (z, x) in self.links[q..q + BLOCK].iter_mut().zip(&l) {
                *z = x * self.lage.links;
            }
            for (z, x) in self.rechts[q..q + BLOCK].iter_mut().zip(&r) {
                *z = x * self.lage.rechts;
            }
            self.p += BLOCK;
        }
        true
    }
}

/// Höchstens ein Faden je Lage und nie mehr als die halbe Maschine: Ton und Zeichnen laufen weiter.
fn faeden(lagen: usize) -> usize {
    let kerne = std::thread::available_parallelism().map_or(1, usize::from);
    lagen.clamp(1, (kerne / 2).max(1))
}

/// Singt alle Lagen über das ganze Stück. `weiter(anteil)` meldet Fortschritt 0…1, `false` bricht ab.
pub(super) fn singe(
    lagen: &[Lage],
    b: &Buehne,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<Gesang, Abgebrochen> {
    singe_mit(lagen, b, faeden(lagen.len()), STUECK, weiter)
}

pub(super) fn singe_mit(
    lagen: &[Lage],
    b: &Buehne,
    faeden: usize,
    stueck: usize,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<Gesang, Abgebrochen> {
    let frames = b.vorrat.frames();
    let fs = b.vorrat.abtastrate as f32;
    let punkte = frames / linienschritt(b.vorrat.abtastrate) + 1;
    let mut chor: Vec<Saenger> = lagen
        .iter()
        .enumerate()
        .map(|(nr, lage)| {
            let linie = if nr == 0 { punkte } else { 0 };
            Saenger::neu(lage, fs, stueck.min(frames) + BLOCK, linie)
        })
        .collect();
    let mut links = vec![0.0f32; frames];
    let mut rechts = vec![0.0f32; frames];
    let gesamt = (lagen.len() * frames).max(1) as f32;
    let (gesungen, halt) = (AtomicUsize::new(0), AtomicBool::new(false));
    let je_faden = chor.len().div_ceil(faeden.max(1)).max(1);
    // Windows startet jeden Faden mit normalem Vorrang; die Helfer sollen so weit zurückstehen wie der Auftrag selbst.
    let stufe = vorrang();
    let mut von = 0;
    while von < frames {
        let bis = (von + stueck).min(frames);
        std::thread::scope(|s| {
            let mut gruppen = chor.chunks_mut(je_faden);
            let eigene = gruppen.next();
            for gruppe in gruppen {
                let (gesungen, halt) = (&gesungen, &halt);
                s.spawn(move || {
                    setze_vorrang(stufe);
                    for x in gruppe {
                        x.singe(b, von, bis, &mut || {
                            gesungen.fetch_add(MELDUNG, Ordering::Relaxed);
                            !halt.load(Ordering::Relaxed)
                        });
                    }
                });
            }
            // Nur dieser Faden darf `weiter` rufen; er singt mit und hält die anderen an.
            for x in eigene.into_iter().flatten() {
                let ganz = x.singe(b, von, bis, &mut || {
                    let n = gesungen.fetch_add(MELDUNG, Ordering::Relaxed);
                    weiter((n as f32 / gesamt).min(1.0))
                });
                if !ganz {
                    halt.store(true, Ordering::Relaxed);
                    break;
                }
            }
        });
        if halt.load(Ordering::Relaxed) {
            return Err(Abgebrochen);
        }
        for x in &chor {
            for (z, y) in links[von..bis].iter_mut().zip(&x.links) {
                *z += y;
            }
            for (z, y) in rechts[von..bis].iter_mut().zip(&x.rechts) {
                *z += y;
            }
        }
        von = bis;
    }
    let linie = chor
        .first_mut()
        .map_or_else(|| vec![0.0; punkte], |x| std::mem::take(&mut x.linie));
    Ok(Gesang {
        links,
        rechts,
        linie,
    })
}
