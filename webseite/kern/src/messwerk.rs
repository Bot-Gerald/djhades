//! Das Messwerk: macht aus dem Ton einer Spur die Messbilder, die die Gerätefenster zeichnen. Läuft in einem Web Worker mit
//! einer eigenen Instanz dieser Kiste; das Studio darin wird nie gebaut.

use crate::audio::abgriff::{
    Augenblick, BILD_BYTES, Bytefolge, MERKER_GEWUENSCHT, Nachlauf, Rechenwerte, Rechner, Verlauf,
    nummeriere, stilles_bild, trage_ein, uhrwerk::Zeit,
};
use crate::audio::effektfolge::Kette;
use crate::audio::geraete::Innen;

/// So viele Quellen misst ein Werk zugleich, wie `FENSTER` in `studio.rs`.
pub const QUELLEN: usize = 6;

struct Quelle {
    kode: u32,
    verlauf: Verlauf,
    nachlauf: Nachlauf,
    gezeigt: f64,
    nummer: u32,
    innen: Innen,
    wann: Augenblick,
}

pub struct Messwerk {
    rechner: Rechner,
    quellen: Vec<Quelle>,
    pub ton: Vec<f32>,
    pub werte: [f64; 14],
    pub bild: Bytefolge,
}

impl Messwerk {
    pub fn neu(rate: u32) -> Self {
        Self {
            rechner: Rechner::neu(rate),
            quellen: (0..QUELLEN)
                .map(|_| Quelle {
                    kode: 0,
                    verlauf: Verlauf::neu(),
                    nachlauf: Nachlauf::default(),
                    gezeigt: 0.0,
                    nummer: 0,
                    innen: Innen::NICHTS,
                    wann: Augenblick::UNBEKANNT,
                })
                .collect(),
            ton: vec![0.0; 2 * 4_096],
            werte: [f64::NAN; 14],
            bild: stilles_bild(MERKER_GEWUENSCHT, 0),
        }
    }

    /// Eine andere Quelle auf diesem Platz: Der alte Klang ist vergessen.
    pub fn waehle(&mut self, platz: usize, kode: u32) {
        if let Some(q) = self.quellen.get_mut(platz)
            && q.kode != kode
        {
            q.kode = kode;
            q.verlauf.leere();
            q.nachlauf = Nachlauf::default();
            q.gezeigt = 0.0;
            q.innen = Innen::NICHTS;
        }
    }

    /// Nimmt `frames` verschachtelte Frames aus [`Self::ton`]. In [`Self::werte`] stehen dazu: Gerätezeit am Ende (s), Tick,
    /// Ticks je Sekunde (0: steht), dann Filter, Hülle, Filterhülle, LFO, Ton, Anschläge, Alter und drei eigene.
    pub fn nimm(&mut self, platz: usize, frames: usize) {
        let w = self.werte;
        let Some(q) = self.quellen.get_mut(platz) else {
            return;
        };
        q.verlauf.nimm(self.ton.get(..2 * frames).unwrap_or(&[]));
        q.wann = Augenblick {
            geraet_s: w[0],
            plan: (w[2] > 0.0).then_some(Zeit {
                tick: w[1],
                ticks_je_s: w[2],
            }),
        };
        q.innen = Innen {
            filter_hz: w[3] as f32,
            huelle: w[4] as f32,
            filterhuelle: w[5] as f32,
            lfo: w[6] as f32,
            ton_hz: w[7] as f32,
            anschlaege: w[8] as u32,
            seit_s: w[9] as f32,
            eigen: [w[10] as f32, w[11] as f32, w[12] as f32],
        };
    }

    /// Rechnet das nächste Bild dieses Platzes bei `bilder` Bildern je Sekunde.
    pub fn rechne(&mut self, platz: usize, bilder: u32) {
        let Some(q) = self.quellen.get_mut(platz) else {
            return;
        };
        self.rechner.lade(&q.verlauf);
        let stand = q.verlauf.gesamt();
        self.bild = self.rechner.bild(&mut q.nachlauf, stand);
        let fein = self.rechner.feinspur(stand, q.verlauf.anfang(), q.wann);
        q.gezeigt = fein.huelle(&mut self.bild, q.gezeigt, bilder.clamp(15, 60));
        trage_ein(
            &mut self.bild,
            q.kode,
            Some(&Rechenwerte {
                innen: q.innen,
                kette: Kette::KEINE,
            }),
        );
        q.nummer = q.nummer.wrapping_add(1);
        nummeriere(&mut self.bild, q.nummer);
    }
}

pub const BYTES: usize = BILD_BYTES;
