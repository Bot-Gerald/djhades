//! Nur Tests: der Mischblock in Stufen zerlegt, je Stufe die Zeit.
//!
//! Der Mixer rechnet einen Block Frame für Frame, und in jedem Frame alle Kanäle nacheinander. So lässt sich nicht
//! messen, was eine Stufe kostet — ein Zeitgeber je Frame und Stufe wäre teurer als die Stufe. Hier läuft derselbe
//! Block in Stufen: erst der Sequenzer für alle Frames, dann das Lesen aller Decks für alle Frames, dann der Trim,
//! der Isolator … — jede Stufe ein Durchgang über den ganzen Block, mit einem Zeitgeber davor und dahinter. Jeder
//! Baustein bekommt dabei genau die Rufe, die er im Mixer bekommt, in derselben Reihenfolge je Kanal (die Bausteine
//! eines Kanals teilen keinen Zustand mit denen eines anderen).

use super::{Blockpegel, Mixer, Summenpegel, kreuz};
use crate::audio::Effekttyp;
use crate::audio::dsp::{Band, Isolator};
use crate::audio::ohr::quellen::{CUT, GLOBAL};

/// Die Stufen in Reihenfolge des Signalwegs (Spalte `stufe` der Ablage).
pub(crate) const STUFEN: [&str; 15] = [
    "blockanfang",
    "sequenzer-stimmen",
    "quellen-summe",
    "deck-lesen-durchreichen",
    "deck-lesen-wandeln",
    "trim",
    "eq-glaetter-blende",
    "isolator",
    "filter",
    "insert-und-effektfolge",
    "pegel-vor-und-nach",
    "fader-crossfader-send-summe",
    "master-vor-effekt-fx-summenregler",
    "master-ausgang-truepeak",
    "blockende-messe",
];

/// Welcher Weg den Kanalzug rechnet.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Weg {
    Einzeln,
    /// Der Kanalzug über den Blockweg ([`super::kanalblock`]), wo er gilt.
    Block,
}

/// Die Puffer einer Zerlegung: im Test angelegt, vor dem ersten Zeitgeber.
pub(crate) struct Zerlegungspuffer {
    frames: usize,
    l: Vec<f32>,
    r: Vec<f32>,
    beat: Vec<f32>,
    /// Die rechte Seite des Sequenzers.
    beat_r: Vec<f32>,
    summe_l: Vec<f32>,
    summe_r: Vec<f32>,
    fx_l: Vec<f32>,
    fx_r: Vec<f32>,
    g: Vec<[f32; 4]>,
}

impl Zerlegungspuffer {
    pub(crate) fn neu(frames: usize) -> Self {
        let kanal = crate::deck::MAX_KANAELE * frames;
        Self {
            frames,
            l: vec![0.0; kanal],
            r: vec![0.0; kanal],
            beat: vec![0.0; frames],
            beat_r: vec![0.0; frames],
            summe_l: vec![0.0; frames],
            summe_r: vec![0.0; frames],
            fx_l: vec![0.0; frames],
            fx_r: vec![0.0; frames],
            g: vec![[0.0; 4]; kanal],
        }
    }
}

impl Mixer {
    /// Ein Block in Stufen (siehe Moduldoku). `aus` ist stereo verschachtelt, `zeiten` bekommt je Stufe die
    /// Nanosekunden dieses Blocks. `durchreichen` sagt, welche Kanäle ihre Quelle ohne Wandler lesen (gleiche Rate);
    /// die anderen zählen unter „deck-lesen-wandeln“.
    pub(crate) fn zerlegt_rendern_fuer_test(
        &mut self,
        aus: &mut [f32],
        p: &mut Zerlegungspuffer,
        durchreichen: u16,
        weg: Weg,
        zeiten: &mut [u64; STUFEN.len()],
    ) {
        use std::time::Instant;
        let frames = aus.len() / 2;
        assert_eq!(frames, p.frames, "Puffer und Block gleich lang");
        let n = self.aktive_kanaele;
        let mut uhr = Instant::now();
        let stoppe = |stufe: usize, zeiten: &mut [u64; STUFEN.len()], uhr: &mut Instant| {
            let jetzt = Instant::now();
            zeiten[stufe] += jetzt.duration_since(*uhr).as_nanos() as u64;
            *uhr = jetzt;
        };
        zeiten.fill(0);

        // 0: Blockanfang - wie in `rendere_mit_bussen_ereignissen` vor der Schleife.
        self.stereo_messung.leeren();
        let stehend = self.stehende_kanaele();
        self.live_grenze_setzen(stehend);
        for kanaele_eines_decks in self.eq.iter_mut() {
            for iso in kanaele_eines_decks.iter_mut() {
                iso.saeubere();
            }
        }
        for f in self.filter.iter_mut() {
            f.saeubere();
        }
        self.sequenzer.saeubere();
        for folge in &mut self.effektfolgen {
            folge.saeubere();
        }
        self.zeitlinien_clips.beginne_block(0);
        self.zeitlinien_clips.sieh_auftrag(0);
        for spieler in self.deck_clips.iter_mut() {
            spieler.beginne_block(0);
            spieler.sieh_auftrag(0);
        }
        let mut vor_fader = Blockpegel::still();
        let mut nach_fader = Blockpegel::still();
        let mut master = Summenpegel::still();
        stoppe(0, zeiten, &mut uhr);

        // 1: der globale Sequenzer mit seinen Stimmen, sein Pegel und das Livebudget.
        for (b, b_r) in p.beat.iter_mut().zip(p.beat_r.iter_mut()) {
            let (roh, roh_r) = self.sequenzer.naechstes_stereo();
            let zuwachs = self.sequenzer.live_zuwachs();
            let pegel = self.seq_gain.naechstes();
            *b = roh * pegel;
            *b_r = roh_r * pegel;
            if zuwachs || self.live_pruefen {
                self.live_budget_pruefen();
            }
        }
        stoppe(1, zeiten, &mut uhr);

        // 2: die Quellen, die an den Kanälen vorbei in die Summe gehen (Testton, Schnitt, Mikrofon, Zeitlinie).
        for f in 0..frames {
            let ton = if self.testton.ruht() {
                0.0
            } else {
                self.testton.naechstes()
            };
            let (schnitt_l, schnitt_r) = self.schnitt.naechstes();
            let _ = self.seq_anteil.naechstes();
            let (beat_summe, beat_summe_r) = (p.beat[f], p.beat_r[f]);
            self.ear_sources.frame(CUT, f, schnitt_l, schnitt_r);
            let (mikro_l, mikro_r, _, _) = self.mithoerer.naechstes();
            let (zl, zr) = self.zeitlinien_clips.naechstes();
            p.summe_l[f] = ton + beat_summe + schnitt_l + mikro_l + zl;
            p.summe_r[f] = ton + beat_summe_r + schnitt_r + mikro_r + zr;
            p.fx_l[f] = p.summe_l[f];
            p.fx_r[f] = p.summe_r[f];
        }
        stoppe(2, zeiten, &mut uhr);

        let wach: Vec<usize> = (0..n).filter(|i| (stehend >> (i & 15)) & 1 == 0).collect();
        if weg == Weg::Block {
            // Der Blockweg, wie die Mischschleife ihn ruft: Teilblock für Teilblock, je Kanal seine Stufen, jede mit eigener
            // Uhr. Die Bandfaktoren und die Blende zählen hier unter „isolator“ (eine Stufe des Blockwegs).
            let maske = self.kanalblock_maske(stehend, 0);
            let mut start = 0;
            while start < frames {
                let m = super::kanalblock::TEIL.min(frames - start);
                let mut rest = maske;
                while rest != 0 {
                    let i = rest.trailing_zeros() as usize;
                    rest &= rest - 1;
                    let lesen = if (durchreichen >> (i & 15)) & 1 != 0 {
                        3
                    } else {
                        4
                    };
                    let mut t = Instant::now();
                    let mut runde = |stufe: usize, zeiten: &mut [u64; STUFEN.len()]| {
                        let jetzt = Instant::now();
                        zeiten[stufe] += jetzt.duration_since(t).as_nanos() as u64;
                        t = jetzt;
                    };
                    self.kb_lesen(i, m);
                    runde(lesen, zeiten);
                    self.kb_trim(i, m);
                    runde(5, zeiten);
                    self.kb_isolator(i, m);
                    runde(7, zeiten);
                    self.kb_filter(i, m);
                    runde(8, zeiten);
                    self.kb_insert(i, m);
                    runde(9, zeiten);
                    self.kb_pegel_vor(i, m, false, &mut vor_fader);
                    runde(10, zeiten);
                    self.kb_fader(i, m);
                    runde(11, zeiten);
                    self.kb_pegel_nach(i, m, &mut nach_fader);
                    runde(10, zeiten);
                    self.kb_summanden(i, m);
                    // In die Summen wie in der Mischschleife: je Frame in der Reihenfolge der Kanäle.
                    for f in 0..m {
                        let [lx, rx, lxs, rxs] = self.kanalblock.wert(i, f);
                        p.summe_l[start + f] += lx;
                        p.summe_r[start + f] += rx;
                        p.fx_l[start + f] += lxs;
                        p.fx_r[start + f] += rxs;
                    }
                    runde(11, zeiten);
                }
                start += m;
            }
            uhr = Instant::now();
        } else {
            // 3/4: Lesen der Decks (Wandler eingeschlossen), Kanal für Kanal über den Block.
            for &i in &wach {
                let von = Instant::now();
                for f in 0..frames {
                    let (l, r) = self.decks[i].naechster_frame();
                    p.l[i * frames + f] = l;
                    p.r[i * frames + f] = r;
                }
                let dauer = von.elapsed().as_nanos() as u64;
                zeiten[if (durchreichen >> (i & 15)) & 1 != 0 {
                    3
                } else {
                    4
                }] += dauer;
            }
            uhr = Instant::now();

            // 5: Trim.
            for f in 0..frames {
                for &i in &wach {
                    let t = self.trim[i].naechstes();
                    p.l[i * frames + f] *= t;
                    p.r[i * frames + f] *= t;
                }
            }
            stoppe(5, zeiten, &mut uhr);

            // 6: die drei Bandfaktoren und die Blende des Isolators.
            for f in 0..frames {
                for &i in &wach {
                    let g_tief = self.eq_gain[i][Band::Tief.index()].naechstes();
                    let g_mitte = self.eq_gain[i][Band::Mitte.index()].naechstes();
                    let g_hoch = self.eq_gain[i][Band::Hoch.index()].naechstes();
                    let neutral = g_tief == 1.0 && g_mitte == 1.0 && g_hoch == 1.0;
                    self.eq_blende[i].setze_ziel(if neutral { 0.0 } else { 1.0 });
                    let blende = self.eq_blende[i].naechstes();
                    p.g[i * frames + f] = [g_tief, g_mitte, g_hoch, blende];
                }
            }
            stoppe(6, zeiten, &mut uhr);

            // 7: der Isolator (immer gerechnet) und die Wahl über die Blende.
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    let [g_tief, g_mitte, g_hoch, blende] = p.g[k];
                    let (roh_l, roh_r) = (p.l[k], p.r[k]);
                    let [eq_links, eq_rechts] = &mut self.eq[i];
                    let (iso_l, iso_r) = Isolator::schritt_stereo(
                        eq_links, eq_rechts, roh_l, roh_r, g_tief, g_mitte, g_hoch,
                    );
                    let (eq_l, eq_r) = if blende <= 0.0 {
                        (roh_l, roh_r)
                    } else if blende >= 1.0 {
                        (iso_l, iso_r)
                    } else {
                        (
                            roh_l + (iso_l - roh_l) * blende,
                            roh_r + (iso_r - roh_r) * blende,
                        )
                    };
                    p.l[k] = eq_l;
                    p.r[k] = eq_r;
                }
            }
            stoppe(7, zeiten, &mut uhr);

            // 8: der Filter.
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    let (l, r) = self.filter[i].schritt(p.l[k], p.r[k]);
                    p.l[k] = l;
                    p.r[k] = r;
                }
            }
            stoppe(8, zeiten, &mut uhr);

            // 9: Insert-Slot und Effektfolge.
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    let (l, r) = self.kanalfx[i].schritt(p.l[k], p.r[k]);
                    let (l, r) = self.effektfolgen[i].schritt(l, r);
                    p.l[k] = l;
                    p.r[k] = r;
                }
            }
            stoppe(9, zeiten, &mut uhr);

            // 10 und 11 verschränkt wie im Mixer: Pegel vor dem Fader, Fader, Pegel dahinter, Crossfader, Summe, Send.
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    vor_fader.nimm(i, p.l[k], p.r[k]);
                }
            }
            let pegel_vor = uhr.elapsed().as_nanos() as u64;
            uhr = Instant::now();
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    let fa = self.fader[i].naechstes();
                    p.l[k] *= fa;
                    p.r[k] *= fa;
                }
            }
            let fader = uhr.elapsed().as_nanos() as u64;
            uhr = Instant::now();
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    nach_fader.nimm(i, p.l[k], p.r[k]);
                }
            }
            zeiten[10] += pegel_vor + uhr.elapsed().as_nanos() as u64;
            uhr = Instant::now();
            for f in 0..frames {
                for &i in &wach {
                    let k = i * frames + f;
                    let (l, r) = (p.l[k], p.r[k]);
                    let x = self.xfade[i].naechstes();
                    p.summe_l[f] += l * x;
                    p.summe_r[f] += r * x;
                    let s = self.deck_send[i].naechstes();
                    p.fx_l[f] += l * x * s;
                    p.fx_r[f] += r * x * s;
                }
            }
            zeiten[11] += fader;
            stoppe(11, zeiten, &mut uhr);
        }

        // 12: Master-Isolator und -Filter, Effekt-Slot, Summenregler.
        for f in 0..frames {
            self.ear_sources
                .frame(GLOBAL, f, p.beat[f] * 1.0, p.beat_r[f] * 1.0);
            let (summe_l, summe_r) = self.master_kette.vor_effekt(p.summe_l[f], p.summe_r[f]);
            let send = self.fx_send.naechstes();
            let (fx_l, fx_r) = (p.fx_l[f], p.fx_r[f]);
            let (echo_l, echo_r) = if self.fx_typ == Effekttyp::Echo {
                self.echo.schritt(fx_l * send, fx_r * send)
            } else if self.echo.ruht() {
                (0.0, 0.0)
            } else {
                self.echo.schritt(0.0, 0.0)
            };
            let (hall_l, hall_r) = if self.fx_typ == Effekttyp::Hall {
                self.hall.schritt(fx_l * send, fx_r * send)
            } else if self.hall.ruht() {
                (0.0, 0.0)
            } else {
                self.hall.schritt(0.0, 0.0)
            };
            let m = self.master.naechstes();
            p.summe_l[f] = (summe_l + (echo_l + hall_l)) * m;
            p.summe_r[f] = (summe_r + (echo_r + hall_r)) * m;
        }
        stoppe(12, zeiten, &mut uhr);

        // 13: die Ausgangsstufe (True-Peak, Überabtastung, Limiter) und die Blende zur Dateivorschau.
        for (f, paar) in aus.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            let (roh_l, roh_r) = (p.summe_l[f], p.summe_r[f]);
            let live = self.master_kette.ausgang(roh_l, roh_r);
            self.vorschau_anteil.setze_ziel(0.0);
            let anteil = self.vorschau_anteil.naechstes();
            let (links, rechts) = if anteil > 0.0 {
                kreuz(live, self.vorschau_letzter, anteil)
            } else {
                live
            };
            master.nimm(roh_l, roh_r);
            self.stereo_messung.nimm(links, rechts);
            paar[0] = links;
            paar[1] = rechts;
        }
        stoppe(13, zeiten, &mut uhr);

        // 14: Blockende.
        self.messe(
            &vor_fader,
            &nach_fader,
            master,
            Summenpegel::still(),
            frames,
        );
        self.ear_sources.finish(frames);
        self.schnitt.melde();
        for deck in self.decks.iter_mut().take(n) {
            deck.zaehler_veroeffentlichen();
        }
        stoppe(14, zeiten, &mut uhr);
    }
}
