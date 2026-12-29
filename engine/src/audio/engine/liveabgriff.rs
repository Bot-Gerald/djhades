//! Der Mixer am Live-Abgriff.
//!
//! Läuft im Callback. Was ohne Zuschauer übrig bleibt, steht im Modulkopf von `abgriff.rs`: je Block ein Laden und zwei
//! Vergleiche, je Frame ein Vergleich und je Kanal außerhalb des Blockwegs einer.

use super::super::abgriff::{GLOBAL, Rechenwerte, Stelle, Zapfstelle};
use super::super::sequenzer::Sequenzer;
use super::Mixer;
use crate::deck::MAX_KANAELE;

pub(super) type Kanalwerte = [(f32, f32); MAX_KANAELE];

/// Der Sequenzer an einer Adresse. Frei, weil die Zapfstelle daneben geliehen ist.
#[inline]
fn sequenzer<'a>(
    global: &'a mut Sequenzer,
    decks: &'a mut [Option<Box<Sequenzer>>; MAX_KANAELE],
    adresse: u8,
) -> Option<&'a mut Sequenzer> {
    if adresse == GLOBAL {
        return Some(global);
    }
    decks.get_mut(usize::from(adresse))?.as_deref_mut()
}

impl Mixer {
    /// Hängt die Zapfstelle ein. Läuft beim Streamaufbau, nie im Callback.
    pub(crate) fn live_abgriff_setzen(&mut self, zapfstelle: Zapfstelle) {
        self.live_abgriff = Some(Box::new(zapfstelle));
    }

    /// Am Blockanfang. `ab`: sein Geräteframe. `None`: Niemand sieht zu; sonst die gemessenen Kanäle als Bits.
    pub(super) fn live_beginnen(&mut self, ab: Option<u64>, frames: usize) -> Option<u16> {
        let zapfstelle = self.live_abgriff.as_deref_mut()?;
        let (global, decks) = (&mut self.sequenzer, &mut self.sequenzer_deck);
        let sieht = zapfstelle.beginne_block(ab, frames, |adresse, spuren| {
            if let Some(sequenzer) = sequenzer(global, decks, adresse) {
                sequenzer.live_spuren(spuren);
            }
        });
        zapfstelle.melde_ohne_kick(|adresse, an| {
            if let Some(sequenzer) = sequenzer(global, decks, adresse) {
                sequenzer.live_ohne_kick(an);
            }
        });
        sieht.then(|| zapfstelle.kanaele())
    }

    /// Je Frame, nach der Mischschleife, nur mit Zuschauern. Gelesene Werte gehen auf null, denn wer im nächsten Frame
    /// nicht rechnet, gibt nichts. `studio`: der globale Sequenzer hinter seinen Griffen, vor dem Hörpegel.
    #[inline]
    pub(super) fn live_frame(
        &mut self,
        kanaele: &mut Kanalwerte,
        studio: (f32, f32),
        blockweg: u16,
        teilframe: usize,
    ) {
        let Some(zapfstelle) = self.live_abgriff.as_deref_mut() else {
            return;
        };
        let (global, decks) = (&mut self.sequenzer, &mut self.sequenzer_deck);
        let kanalblock = &self.kanalblock;
        zapfstelle.frame(|stelle| match stelle {
            Stelle::Spur { adresse, stimme } => sequenzer(global, decks, adresse)
                .map_or((0.0, 0.0), |s| s.live_wert(usize::from(stimme))),
            Stelle::OhneKick(adresse) => {
                sequenzer(global, decks, adresse).map_or((0.0, 0.0), Sequenzer::live_wert_ohne_kick)
            }
            Stelle::Kanal(k) if (blockweg >> (k & 15)) & 1 != 0 => {
                let [links, rechts, ..] = kanalblock.wert(usize::from(k), teilframe);
                (links, rechts)
            }
            Stelle::Kanal(k) => kanaele
                .get_mut(usize::from(k))
                .map(std::mem::take)
                .unwrap_or_default(),
            Stelle::Studio => studio,
            Stelle::Summe | Stelle::Keine => (0.0, 0.0),
        });
    }

    /// Am Blockende, nur mit Zuschauern. `stille`: So viele Frames hat der ruhende Mixer nicht gerechnet, sie zählen als
    /// null.
    pub(super) fn live_beenden(&mut self, stille: usize) {
        let Some(zapfstelle) = self.live_abgriff.as_deref_mut() else {
            return;
        };
        let (global, decks) = (&mut self.sequenzer, &mut self.sequenzer_deck);
        zapfstelle.beende_block(stille, |adresse, stimme| {
            let spur = usize::from(stimme);
            sequenzer(global, decks, adresse).map_or(Rechenwerte::NICHTS, |s| Rechenwerte {
                innen: s.innen(spur),
                kette: s.kette(spur),
            })
        });
    }

    /// Der fertige Block der Summe, hinter der Master-Kette. Den kennt erst der Callback.
    pub(crate) fn zapfe_summe(&mut self, block: &[f32], kanaele: usize) {
        if let Some(zapfstelle) = self.live_abgriff.as_deref_mut() {
            zapfstelle.summe(block, kanaele);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::abgriff::{Leser, baue};
    use super::*;
    use crate::audio::Stimme;
    use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
    use crate::deck::DeckId;
    use crate::decode::TrackPuffer;
    use std::sync::Arc;

    const SR: f32 = 48_000.0;
    const BLOCK: usize = 480;

    fn schicke(m: &mut Mixer, befehl: impl Into<AudioBefehl>) {
        assert!(m.befehl(befehl).is_none());
    }

    /// Drei Kanäle: Deck A spielt einen Sinus (Blockweg), Deck B führt einen eigenen Sequenzer (Mischschleife), C ist
    /// leer; dazu der globale Sequenzer mit einer Kick auf jedem Viertel und einer Snare auf der Eins.
    fn szene() -> Mixer {
        let mut m = Mixer::neu(SR);
        schicke(&mut m, AudioBefehl::KanaeleSetzen(3));
        let pcm: Vec<f32> = (0..96_000)
            .flat_map(|n| {
                let x = 0.2 * (std::f32::consts::TAU * 220.0 * n as f32 / SR).sin();
                [x, 0.5 * x]
            })
            .collect();
        let ton = Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            48_000,
            96_000,
        ));
        schicke(&mut m, AudioBefehl::DeckLade(DeckId::A, ton));
        schicke(&mut m, AudioBefehl::DeckPlay(DeckId::A));
        schicke(
            &mut m,
            AudioBefehl::SeqDeckSetzen(DeckId::B, Some(Box::new(Sequenzer::neu(SR)))),
        );
        for deck in [DeckId::A, DeckId::B] {
            schicke(&mut m, AudioBefehl::DeckGainDb(deck, 0.0));
        }
        for adresse in [Seqadresse::Global, Seqadresse::Deck(DeckId::B)] {
            for schritt in [0, 4, 8, 12] {
                schicke(
                    &mut m,
                    SeqBefehl::Schritt(Stimme::Kick, schritt, true).an(adresse),
                );
            }
            schicke(&mut m, SeqBefehl::GainDb(0.0).an(adresse));
        }
        // Im globalen Sequenzer klingt dazu eine Snare: die Musik ohne die Kick.
        schicke(
            &mut m,
            SeqBefehl::Schritt(Stimme::Snare, 0, true).an(Seqadresse::Global),
        );
        for adresse in [Seqadresse::Global, Seqadresse::Deck(DeckId::B)] {
            schicke(&mut m, SeqBefehl::Start.an(adresse));
        }
        m
    }

    const KICK: Stelle = Stelle::Spur {
        adresse: GLOBAL,
        stimme: 0,
    };

    /// Alles, was hier wählbar ist, und ob es in der Szene klingt.
    const STELLEN: [(Stelle, bool); 12] = [
        (KICK, true),
        (Stelle::Studio, true),
        (Stelle::OhneKick(GLOBAL), true),
        (Stelle::OhneKick(1), false),
        (
            Stelle::Spur {
                adresse: 1,
                stimme: 0,
            },
            true,
        ),
        (Stelle::Kanal(0), true),
        (Stelle::Kanal(1), true),
        (Stelle::Summe, true),
        (Stelle::Kanal(2), false),
        (Stelle::Kanal(9), false),
        (
            Stelle::Spur {
                adresse: 5,
                stimme: 0,
            },
            false,
        ),
        (
            Stelle::Spur {
                adresse: GLOBAL,
                stimme: 2,
            },
            false,
        ),
    ];

    /// Rendert `bloecke` Blöcke am Stück, die Summe geht wie im Callback hinterher in ihre Messstelle.
    fn lauf(m: &mut Mixer, bloecke: usize) -> Vec<f32> {
        let mut ton = vec![0.0f32; 2 * BLOCK * bloecke];
        crate::haufenzaehler::nullen();
        for block in ton.as_chunks_mut::<{ 2 * BLOCK }>().0 {
            m.rendere(block, 2);
            m.zapfe_summe(block, 2);
        }
        let heap = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(heap, (0, 0), "der Abgriff ruft den Haufen");
        ton
    }

    fn mit_abgriff(mut m: Mixer) -> (Mixer, Leser) {
        let (zapfstelle, leser) = baue(SR as u32);
        m.live_abgriff_setzen(zapfstelle);
        (m, leser)
    }

    fn spitze(frames: &[[f32; 2]]) -> f32 {
        frames.iter().flatten().fold(0.0, |a, x| a.max(x.abs()))
    }

    /// Der Mixer des Studios zeigt, was in die Datei geht: Der Hörpegel ändert die Summe am Ausgang und am Studio
    /// kein Bit.
    #[test]
    fn das_studio_steht_vor_dem_hoerpegel() {
        let mitschnitt = |db: f32| {
            let mut m = szene();
            for deck in [DeckId::A, DeckId::B] {
                schicke(&mut m, AudioBefehl::DeckGainDb(deck, -120.0));
            }
            schicke(&mut m, SeqBefehl::GainDb(db).an(Seqadresse::Global));
            let (mut m, mut leser) = mit_abgriff(m);
            let _zuschauer = [Stelle::Studio, Stelle::Summe]
                .map(|s| leser.abgriff_fuer_test().zuschauen(s, 30).expect("frei"));
            // Der Ring einer Messstelle fasst eine Viertelsekunde: in drei Zügen lesen, der zweite Schlag gehört dazu.
            let mut toene = [Vec::new(), Vec::new()];
            for _ in 0..3 {
                lauf(&mut m, 20);
                for (ton, stelle) in toene.iter_mut().zip([Stelle::Studio, Stelle::Summe]) {
                    ton.extend(leser.alles_fuer_test(stelle));
                }
            }
            toene
        };
        let [laut, summe_laut] = mitschnitt(0.0);
        let [leise, summe_leise] = mitschnitt(-30.0);
        assert!(spitze(&laut) > 0.05, "Kontrolle gegen Stille");
        assert!(
            laut.as_flattened() == leise.as_flattened(),
            "der Hörpegel ändert, was der Mixer zeigt"
        );
        let ende = 10 * BLOCK..;
        assert!(
            spitze(&summe_leise[ende.clone()]) < 0.05 * spitze(&summe_laut[ende]),
            "Kontrolle: am Ausgang wird es leise"
        );
    }

    /// Alle Quellen zugleich, jede liefert ihren Ton, eine leere null — und an der Ausgabe ändert sich kein Bit.
    /// Zwölf Quellen in einem Lauf; die Summe ist Bit für Bit, was der Callback ausgibt. Danach sieht niemand mehr zu, und
    /// es kommt nichts mehr.
    #[test]
    fn alle_quellen_kommen_zugleich_an_und_die_ausgabe_bleibt_bitgleich() {
        let bezug = lauf(&mut szene(), 20);
        assert!(bezug.iter().any(|x| x.abs() > 0.05), "der Bezug klingt");
        let (mut m, mut leser) = mit_abgriff(szene());
        let zuschauer = STELLEN.map(|(stelle, _)| {
            leser
                .abgriff_fuer_test()
                .zuschauen(stelle, 30)
                .expect("frei")
        });
        let ton = lauf(&mut m, 20);
        assert!(
            ton.iter()
                .zip(&bezug)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "der Abgriff verändert den Ton"
        );
        for (stelle, klingt) in STELLEN {
            let frames = leser.alles_fuer_test(stelle);
            assert_eq!(frames.len(), 20 * BLOCK, "{stelle:?}: jeder Frame kam an");
            let spitze = spitze(&frames);
            assert_eq!(spitze > 0.05, klingt, "{stelle:?}: {spitze}");
            if !klingt {
                assert_eq!(spitze, 0.0, "{stelle:?}");
            }
            if stelle == Stelle::Summe {
                assert!(frames.as_flattened() == ton, "die Summe weicht ab");
            }
        }
        drop(zuschauer);
        lauf(&mut m, 4);
        for (stelle, _) in STELLEN {
            assert!(leser.alles_fuer_test(stelle).is_empty(), "{stelle:?}");
        }
    }

    /// Jede Quelle sieht allein dasselbe wie neben zehn anderen.
    #[test]
    fn allein_kommt_dasselbe_wie_neben_anderen() {
        let hole = |stellen: &[Stelle]| {
            let (mut m, mut leser) = mit_abgriff(szene());
            let _zuschauer: Vec<_> = stellen
                .iter()
                .map(|s| leser.abgriff_fuer_test().zuschauen(*s, 30).expect("frei"))
                .collect();
            lauf(&mut m, 20);
            stellen
                .iter()
                .map(|s| leser.alles_fuer_test(*s))
                .collect::<Vec<_>>()
        };
        let alle = hole(&STELLEN.map(|(stelle, _)| stelle));
        for ((stelle, _), zusammen) in STELLEN.into_iter().zip(alle) {
            assert!(hole(&[stelle])[0] == zusammen, "{stelle:?}");
        }
    }

    #[test]
    fn der_blockweg_gibt_dieselben_frames() {
        let hole = |schleife: bool| {
            let mut m = szene();
            m.kanalblock_aus = schleife;
            let (mut m, mut leser) = mit_abgriff(m);
            let _zuschauer = leser
                .abgriff_fuer_test()
                .zuschauen(Stelle::Kanal(0), 30)
                .expect("frei");
            lauf(&mut m, 20);
            (
                leser.alles_fuer_test(Stelle::Kanal(0)),
                m.kanalbloecke_gerechnet,
            )
        };
        let (block, gerechnet) = hole(false);
        let (schleife, keiner) = hole(true);
        assert!(
            gerechnet > 0 && keiner == 0,
            "{gerechnet} gegen {keiner} Blöcke"
        );
        assert!(spitze(&block) > 0.1);
        assert!(block == schleife, "die Frames weichen ab");
        // Rechts steht die halbe Amplitude: Die Seiten sind nicht vertauscht.
        assert!(block.iter().all(|[l, r]| (r - 0.5 * l).abs() < 1e-4));
    }

    /// Ein ruhender Mixer rechnet keine Frames; das Bild bekommt trotzdem Stille statt eines Standbilds.
    #[test]
    fn in_der_ruhe_kommt_stille() {
        let (mut m, mut leser) = mit_abgriff(Mixer::neu(SR));
        let _zuschauer = leser
            .abgriff_fuer_test()
            .zuschauen(Stelle::Kanal(0), 30)
            .expect("frei");
        lauf(&mut m, 10);
        let frames = leser.alles_fuer_test(Stelle::Kanal(0));
        assert_eq!(frames.len(), 10 * BLOCK);
        assert_eq!(spitze(&frames), 0.0);
    }

    #[test]
    fn der_sequenzer_misst_nur_was_jemand_sieht() {
        let (mut m, leser) = mit_abgriff(szene());
        let zuschauer = leser.abgriff_fuer_test().zuschauen(KICK, 30);
        lauf(&mut m, 1);
        assert_eq!(m.sequenzer.live_spuren_fuer_test(), 1);
        drop(zuschauer);
        lauf(&mut m, 1);
        assert_eq!(m.sequenzer.live_spuren_fuer_test(), 0);
        let zuschauer = leser
            .abgriff_fuer_test()
            .zuschauen(Stelle::OhneKick(GLOBAL), 30);
        lauf(&mut m, 1);
        assert!(m.sequenzer.live_ohne_kick_fuer_test());
        drop(zuschauer);
        lauf(&mut m, 1);
        assert!(!m.sequenzer.live_ohne_kick_fuer_test());
    }

    /// Hinter jedem Block einer Spur steht, was ihr Klang rechnet.
    #[test]
    fn die_marke_traegt_die_innenwerte_der_spur() {
        let (mut m, mut leser) = mit_abgriff(szene());
        let _zuschauer = [KICK, Stelle::Kanal(0)]
            .map(|s| leser.abgriff_fuer_test().zuschauen(s, 30).expect("frei"));
        let mut hole = |bloecke| {
            lauf(&mut m, bloecke);
            leser.alles_fuer_test(KICK);
            leser.innen_fuer_test(KICK)
        };
        let frisch = hole(1);
        assert_eq!(frisch.anschlaege, 1);
        assert!((frisch.seit_s - 0.01).abs() < 0.001, "{}", frisch.seit_s);
        let spaeter = hole(9);
        assert_eq!(spaeter.anschlaege, 1);
        assert!((spaeter.seit_s - 0.1).abs() < 0.001, "{}", spaeter.seit_s);
    }
}
