//! Das gemeinsame Livebudget aller Sequenzer.
//!
//! Eine Grenze für die Summe der Stimmeneinheiten, die alle gerechneten Sequenzer zugleich rechnen: der globale und die
//! Deck-Sequenzer innerhalb der Kanalzahl (dahinter rechnet ohnehin keiner). Sie folgt je Block aus dem Kostenmodell
//! [`live_grenze`] — wache Kanalzüge, Rate, Ohr — und liegt zwischen [`LIVE_STIMMEN_MINDESTENS`] und [`LIVE_VOICE_LIMIT`].
//! Angeschlagen wird immer. Erst wenn ein Frame die Summe über die Grenze hebt, geben die Sequenzer mit den meisten
//! Stimmen ihre unwichtigsten ab, bis alle auf demselben Stand sind — gerecht im Sinn von „max-min“: Wer wenige Stimmen
//! hat, verliert keine.
use super::{LIVE_VOICE_LIMIT, Mixer};
use crate::deck::MAX_KANAELE;

/// Das Kostenmodell der Grenze: Nanosekunden je Frame am Referenzrechner (sechs Kerne, zwölf Threads),
/// Release-Testbau (fat LTO), 48 kHz, gemessen mit `kostenaufschluesselung` (fünf Läufe; Mittelwerte je 480er-Block,
/// je Lauf gepaart, die Spannen über die Läufe).
///
/// Die Grenze ist kein fester Wert, sondern der Rest, den die gerechneten Kanalzüge und die Messungen des Ohrs vom
/// Budget übrig lassen: Ein wacher Kanalzug (Isolator, Filter, Messung, Glätter; Deck oder Deck-Sequenzer) kostet mehr
/// als eine Stimme. Bei 48 kHz trägt das Budget mit zwei wachen Kanälen 29 Stimmeneinheiten (mit Ohr und zwei wachen
/// Deck-Sequenzern 28), mit acht 22 (18), mit sechzehn 12 (mit Ohr und sechzehn Decks 11, mit sechzehn Deck-Sequenzern
/// nur noch die Untergrenze 8); die Periode je Frame wächst mit fallender Rate, darum trägt 44,1 kHz mehr (33 bei zwei
/// wachen Kanälen) und 96 kHz weniger (11).
const BUDGET_ANTEIL: f64 = 0.108;
const GRUNDLAST_NS: f64 = 240.0;
const KANAL_NS: f64 = 79.0;
const OHR_NS: f64 = 21.0;
const STIMME_NS: f64 = 62.0;
/// Die Quellen, die das Ohr misst, sobald es an ist: der globale Weg und der Schnitt (`ohr::quellen::GLOBAL`, `CUT`).
/// Dazu kommt je Block jeder wache Kanal mit Deck-Sequenzer.
pub(crate) const OHR_FESTE_QUELLEN: usize = 2;
/// Darunter gibt das Budget keine Stimme ab: Ein Beat bleibt spielbar, auch wo schon die Kanalzüge allein das Budget
/// aufbrauchen (sechzehn wache Deck-Sequenzer mit Ohr, 96 kHz) — dort hält das Modell das Budget nicht, und die
/// Release-Messung sagt es.
pub(crate) const LIVE_STIMMEN_MINDESTENS: usize = 8;

/// Wie viele Stimmeneinheiten das Budget bei `wache_kanaele` gerechneten Kanalzügen und `ohr_quellen` Quellen, die das
/// Ohr misst (0 ohne Ohr), bei dieser Rate trägt, geklemmt auf `LIVE_STIMMEN_MINDESTENS..=LIVE_VOICE_LIMIT`. Einmal je
/// Block, eine Division.
pub(crate) fn live_grenze(wache_kanaele: usize, ohr_quellen: usize, abtastrate: f32) -> usize {
    let periode_ns = 1.0e9 / f64::from(abtastrate.max(1.0));
    let frei = BUDGET_ANTEIL * periode_ns
        - GRUNDLAST_NS
        - wache_kanaele as f64 * KANAL_NS
        - ohr_quellen as f64 * OHR_NS;
    let einheiten = (frei / STIMME_NS).floor();
    if einheiten.is_finite() && einheiten > 0.0 {
        (einheiten as usize).clamp(LIVE_STIMMEN_MINDESTENS, LIVE_VOICE_LIMIT)
    } else {
        LIVE_STIMMEN_MINDESTENS
    }
}

/// Die Zugabe aus der gemessenen Last. Das Kostenmodell oben steht auf einem festen Rechner und kennt weder Effekte noch die
/// übrige Last; gemessen wird sie ohnehin in jedem Block (`AudioCallback::melde_rechenzeit`). Unter [`LAST_STEIGT_BIS`] wächst
/// die Zugabe je Block um eine Einheit bis hierher, zwischen den Schwellen steht sie, darüber fällt sie.
const LIVE_ZUGABE_MAX: usize = 64;
const LAST_STEIGT_BIS: f32 = 0.60;
const LAST_SINKT_AB: f32 = 0.75;
/// Ab hier geht die Zugabe viermal so schnell zurück: Die Frist ist nah.
const LAST_SCHWER: f32 = 0.85;
/// Ein einzelner Block, der länger braucht als seine Periode, nimmt sofort ein Viertel der Zugabe, ohne auf die Glättung zu
/// warten.
const LAST_STOSS: f32 = 1.0;
/// Ein einzelner Block über zwei Perioden ist ein Halt von Windows, keine Last, und zählt gar nicht: Schon einer in der Glättung
/// kostete ein dichtes Muster ein Drittel seiner Zugabe. Folgt gleich der nächste, ist es Last, und die Glättung nimmt ihn bis
/// hierher.
const LAST_HALT: f32 = 2.0;
/// Glättung der Last je Block: bei 10 ms rund 100 ms. Ein einzelner vom Betriebssystem verzögerter Block kippt nichts.
const LAST_GLAETTUNG: f32 = 0.1;

impl Mixer {
    /// Lässt die Grenze der gemessenen Last folgen. Im Steuer-Thread vor `play()`, nur am echten Gerät: Ein
    /// geräteloser Aufbau rechnet im Debugbau und auf fremder Uhr, dort gilt allein das Kostenmodell.
    pub(crate) fn live_luft_ein(&mut self) {
        self.live_luft = true;
    }

    /// Einmal je Block nach dem Rechnen: die Rechenzeit dieses Blocks als Anteil seiner Periode. Ein paar Vergleiche und
    /// eine Multiplikation. Echtzeit-fest.
    #[inline]
    pub(crate) fn live_last_melden(&mut self, anteil: f32) {
        if !self.live_luft || !self.live_budget || !anteil.is_finite() {
            return;
        }
        let halt = anteil > LAST_HALT;
        if halt && !std::mem::replace(&mut self.live_halt, true) {
            return;
        }
        self.live_halt = halt;
        let anteil = anteil.clamp(0.0, LAST_HALT);
        self.live_last += (anteil - self.live_last) * LAST_GLAETTUNG;
        let ab = if anteil > LAST_STOSS && !halt {
            LIVE_ZUGABE_MAX / 4
        } else if self.live_last > LAST_SCHWER {
            8
        } else if self.live_last > LAST_SINKT_AB {
            2
        } else {
            0
        };
        self.live_zugabe = if ab > 0 {
            self.live_zugabe.saturating_sub(ab)
        } else if self.live_last < LAST_STEIGT_BIS {
            (self.live_zugabe + 1).min(LIVE_ZUGABE_MAX)
        } else {
            self.live_zugabe
        };
    }

    pub(crate) fn enable_live_budget(&mut self) {
        self.live_budget = true;
        self.sequenzer.live_ein();
        for seq in self.sequenzer_deck.iter_mut().flatten() {
            seq.live_ein();
        }
    }

    /// Nur Tests: der Callback ohne Livebudget — für die Messfamilie `owned_cpu_gate` in `callback.rs`, die die
    /// Instanzmaschine bei 32 Hauptstimmen und 32 Ausklängen je Block misst (die Decke des Samplers, kein Liveprofil:
    /// Live ließe das Budget so viele neben acht oder sechzehn Decks nie zugleich zu).
    #[cfg(test)]
    pub(crate) fn live_budget_aus_fuer_test(&mut self) {
        self.live_budget = false;
        self.live_pruefen = false;
        self.live_grenze = LIVE_VOICE_LIMIT;
        self.sequenzer.live_aus();
        for seq in self.sequenzer_deck.iter_mut().flatten() {
            seq.live_aus();
        }
    }

    /// Die Summe der Stimmen aller gerechneten Sequenzer — siebzehn Zahlen, keine Schleife über Spuren.
    fn live_summe(&self) -> usize {
        self.sequenzer_deck
            .iter()
            .take(self.aktive_kanaele)
            .flatten()
            .fold(self.sequenzer.live_zahl(), |n, seq| n + seq.live_zahl())
    }

    /// Einmal je Block: die Grenze aus der Zahl der wachen Kanalzüge (`stehend` aus [`Mixer::stehende_kanaele`]) und
    /// der Quellen, die das Ohr misst. Sinkt sie, prüft das Ende des ersten Frames die Summe, auch ohne Anschlag.
    #[inline]
    pub(super) fn live_grenze_setzen(&mut self, stehend: u16) {
        if !self.live_budget {
            return;
        }
        let wach = self
            .aktive_kanaele
            .saturating_sub(stehend.count_ones() as usize);
        let ohr_quellen = if self.ear_sources.enabled {
            OHR_FESTE_QUELLEN
                + self
                    .sequenzer_deck
                    .iter()
                    .take(self.aktive_kanaele)
                    .enumerate()
                    .filter(|(i, seq)| {
                        seq.is_some() && stehend.checked_shr(*i as u32).unwrap_or(0) & 1 == 0
                    })
                    .count()
        } else {
            0
        };
        let neu = live_grenze(wach, ohr_quellen, self.dateivorschau_rate as f32) + self.live_zugabe;
        if neu < self.live_grenze {
            self.live_pruefen = true;
        }
        self.live_grenze = neu;
    }

    #[inline]
    pub(super) fn live_budget_pruefen(&mut self) {
        self.live_pruefen = false;
        if !self.live_budget {
            return;
        }
        let summe = self.live_summe();
        if summe > self.live_grenze {
            self.live_entlasten(summe - self.live_grenze);
        }
    }

    /// Verteilt `zuviel` Abgaben gerecht: Immer gibt der Sequenzer mit den meisten verbleibenden Stimmen eine ab, bei
    /// Gleichstand das Deck mit der höchsten Nummer, der globale zuletzt. Dann gibt jeder seine Zahl auf einmal ab.
    #[cold]
    fn live_entlasten(&mut self, mut zuviel: usize) {
        let mut zahl = [0usize; 1 + MAX_KANAELE];
        let mut abgabe = [0usize; 1 + MAX_KANAELE];
        zahl[0] = self.sequenzer.live_zahl();
        for (platz, seq) in zahl
            .iter_mut()
            .skip(1)
            .zip(self.sequenzer_deck.iter().take(self.aktive_kanaele))
        {
            if let Some(seq) = seq {
                *platz = seq.live_zahl();
            }
        }
        while zuviel > 0 {
            let mut wer = None;
            let mut meiste = 0;
            for (j, (z, a)) in zahl.iter().zip(abgabe.iter()).enumerate() {
                let rest = z.saturating_sub(*a);
                if rest > 0 && rest >= meiste {
                    meiste = rest;
                    wer = Some(j);
                }
            }
            let Some(j) = wer else {
                break;
            };
            if let Some(a) = abgabe.get_mut(j) {
                *a += 1;
            }
            zuviel -= 1;
        }
        let mut abgegeben = self.sequenzer.live_abgeben(abgabe[0]);
        for (seq, k) in self
            .sequenzer_deck
            .iter_mut()
            .take(self.aktive_kanaele)
            .zip(abgabe.iter().skip(1))
        {
            if let Some(seq) = seq.as_deref_mut() {
                abgegeben += seq.live_abgeben(*k);
            }
        }
        self.live_klau = self.live_klau.saturating_add(abgegeben as u64);
    }

    /// Einmal je Block für die Telemetrie. Siebzehn Zahlen, keine Suche je Spur.
    pub(crate) fn live_voice_snapshot(&self) -> (u32, u64) {
        (
            u32::try_from(self.live_summe()).unwrap_or(u32::MAX),
            self.live_klau,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::sequenzer::{Klangart, NotenDauer, NotenInstanzId, Sequenzer, Stimme};
    use crate::commands::AudioBefehl;
    use crate::deck::DeckId;

    fn full_mixer(instanzen: bool, live: bool) -> Mixer {
        full_mixer_mit(instanzen, live, 64)
    }

    /// Sechzehn Kanäle, jeder mit einem Deck-Sequenzer, dazu der globale; je Sequenzer `spuren` Pad-Spuren, die alle
    /// zugleich anschlagen (Raster auf 0/4/8/12) bzw. je eine gehaltene Instanz tragen.
    fn full_mixer_mit(instanzen: bool, live: bool, spuren: usize) -> Mixer {
        let mut mixer = Mixer::neu(48_000.0);
        mixer.sequenzer = Sequenzer::neu_mit_spuren(64, 48_000.0);
        drop(mixer.befehl(AudioBefehl::KanaeleSetzen(16)));
        for d in DeckId::alle() {
            drop(mixer.befehl(AudioBefehl::SeqDeckSetzen(
                d,
                Some(Box::new(Sequenzer::neu_mit_spuren(64, 48_000.0))),
            )));
        }
        if live {
            mixer.enable_live_budget();
        }
        for seq in std::iter::once(&mut mixer.sequenzer)
            .chain(mixer.sequenzer_deck.iter_mut().flatten().map(Box::as_mut))
        {
            seq.setze_stimmen_zahl(spuren as u8);
            seq.setze_bpm(128.0);
            for i in 0..spuren {
                let spur = Stimme::von_index(i);
                seq.setze_klang(spur, Klangart::Pad);
                if instanzen {
                    assert!(
                        seq.starte_instanz(
                            spur,
                            NotenInstanzId::legacy(i),
                            36,
                            100,
                            NotenDauer::Gate
                        )
                        .is_some()
                    );
                } else {
                    for step in [0, 4, 8, 12] {
                        seq.setze_schritt(spur, step, true);
                    }
                }
            }
            if !instanzen {
                seq.starte();
            }
        }
        mixer
    }

    /// Die Zahl der Instanzen über alle Sequenzer — ohne Livebetrieb zählt `live_zahl` nichts.
    fn instanzen_gesamt(mixer: &Mixer) -> usize {
        mixer
            .sequenzer_deck
            .iter()
            .flatten()
            .fold(mixer.sequenzer.aktive_instanzstimmen(), |n, s| {
                n + s.aktive_instanzstimmen()
            })
    }

    /// Die Überlast von 17 × 64 angeforderten Stimmen hält die Grenze — nach jedem Block, im Callback ohne ein Byte
    /// Haufen, und es klingt. Die Abgaben stehen im Lebenszeitzähler. Kontrolle: Ohne Livebetrieb (offline) bleiben
    /// alle 1088 Instanzen stehen; erst das Einschalten gibt ab, im ersten Frame.
    #[test]
    fn globales_livebudget_gilt_fuer_17_sequenzer_ohne_callback_heap() {
        for instanzen in [false, true] {
            let mut mixer = full_mixer(instanzen, true);
            let mut block = [0.0f32; 960];
            let mut peak = 0.0f32;
            let mut hoechste_stimmen = 0;
            // Sechzehn wache Kanalzüge (jeder führt einen Deck-Sequenzer), Ohr aus: die Grenze des Modells.
            let grenze = live_grenze(16, 0, 48_000.0);
            assert!(
                grenze < LIVE_VOICE_LIMIT,
                "das Modell schützt die Grundlast"
            );
            for _ in 0..100 {
                crate::haufenzaehler::nullen();
                mixer.rendere(&mut block, 2);
                let heap = (
                    crate::haufenzaehler::rufe(),
                    crate::haufenzaehler::freigegeben(),
                );
                assert_eq!(heap, (0, 0));
                assert_eq!(mixer.live_grenze, grenze);
                let (stimmen, klau) = mixer.live_voice_snapshot();
                assert!(stimmen as usize <= grenze, "{stimmen}");
                hoechste_stimmen = hoechste_stimmen.max(stimmen);
                assert!(klau >= 1088 - grenze as u64, "{klau}");
                peak = block.iter().fold(peak, |p, x| p.max(x.abs()));
            }
            assert!(peak > 0.001, "Kontrolle: begrenzter Mixer klingt");
            assert_eq!(hoechste_stimmen as usize, grenze);
        }
        let mut offline = full_mixer(true, false);
        let mut block = [0.0f32; 960];
        offline.rendere(&mut block, 2);
        assert_eq!(
            instanzen_gesamt(&offline),
            1088,
            "Offline bleibt vollständig"
        );
        assert_eq!(offline.live_voice_snapshot(), (0, 0));
        offline.enable_live_budget();
        offline.rendere(&mut block, 2);
        assert_eq!(
            offline.live_voice_snapshot().0 as usize,
            live_grenze(16, 0, 48_000.0)
        );
        // Der Ausbau eines Deck-Sequenzers gibt nichts ab — er nimmt nur seine Stimmen mit, und die Grenze steigt.
        let klau = offline.live_voice_snapshot().1;
        drop(offline.befehl(AudioBefehl::SeqDeckSetzen(DeckId::B, None)));
        offline.rendere(&mut block, 2);
        assert!(offline.live_voice_snapshot().0 as usize <= offline.live_grenze);
        assert_eq!(offline.live_voice_snapshot().1, klau);
    }

    /// Die Quellen, die das Ohr bei `deck_seqs` wachen Kanälen mit Deck-Sequenzer misst (ohne Ohr keine).
    fn quellen(ohr: bool, deck_seqs: usize) -> usize {
        if ohr {
            OHR_FESTE_QUELLEN + deck_seqs
        } else {
            0
        }
    }

    /// Die Grenze folgt den wachen Kanalzügen, dem Ohr und der Rate: je wachem Kanal gut eine Stimmeneinheit weniger
    /// (79 / 62 ns), je Quelle des Ohrs ein Drittel (21 / 62 ns), geklemmt zwischen `LIVE_STIMMEN_MINDESTENS` und
    /// `LIVE_VOICE_LIMIT`; bei 44,1 kHz mehr, bei 96 kHz weniger als bei 48 kHz.
    #[test]
    fn grenze_folgt_kanaelen_und_rate() {
        let r48 = 48_000.0;
        assert_eq!(live_grenze(2, 0, r48), 29);
        assert_eq!(live_grenze(2, quellen(true, 2), r48), 28);
        assert_eq!(live_grenze(4, quellen(true, 0), r48), 26);
        assert_eq!(live_grenze(4, quellen(true, 4), r48), 25);
        assert_eq!(live_grenze(8, 0, r48), 22);
        assert_eq!(live_grenze(8, quellen(true, 8), r48), 18);
        assert_eq!(live_grenze(16, 0, r48), 12);
        assert_eq!(live_grenze(16, quellen(true, 0), r48), 11);
        assert_eq!(
            live_grenze(16, quellen(true, 16), r48),
            LIVE_STIMMEN_MINDESTENS
        );
        assert_eq!(live_grenze(2, 0, 44_100.0), 33);
        assert_eq!(live_grenze(2, 0, 96_000.0), 11);
        assert!(live_grenze(16, 0, 44_100.0) > live_grenze(16, 0, r48));
        assert_eq!(live_grenze(16, 0, 192_000.0), LIVE_STIMMEN_MINDESTENS);
        assert_eq!(live_grenze(0, 0, 8_000.0), LIVE_VOICE_LIMIT);
        for ohr in [false, true] {
            let mut vorher = usize::MAX;
            for wach in 0..=16 {
                let g = live_grenze(wach, quellen(ohr, wach), r48);
                assert!(g <= vorher, "fällt mit jedem wachen Kanal");
                assert!(g <= live_grenze(wach, 0, r48), "das Ohr hebt nie");
                vorher = g;
            }
        }
    }

    /// Mit Luft wächst sie über das Kostenmodell hinaus, zwischen den Schwellen steht sie, unter Last geht sie zurück,
    /// und nie unter das Modell. Ein einzelner langer Block nimmt ein Viertel, kein ungültiger Messwert ändert etwas.
    /// Kontrolle: Ohne `live_luft_ein` bleibt alles beim Modell.
    #[test]
    fn die_grenze_folgt_der_gemessenen_last() {
        // Der Anfang jedes klingenden Blocks (`rendere_mit_bussen_ereignissen`).
        let grenze = |mixer: &mut Mixer| {
            let stehend = mixer.stehende_kanaele();
            mixer.live_grenze_setzen(stehend);
            mixer.live_grenze
        };
        let mut mixer = Mixer::neu(48_000.0);
        mixer.enable_live_budget();
        let modell = grenze(&mut mixer);
        assert_eq!(modell, live_grenze(0, 0, 48_000.0));
        for _ in 0..200 {
            mixer.live_last_melden(0.1);
        }
        assert_eq!(grenze(&mut mixer), modell, "ohne Gerät gilt das Modell");

        mixer.live_luft_ein();
        mixer.live_last_melden(0.2);
        assert_eq!(grenze(&mut mixer), modell + 1, "je Block eine Einheit");
        for _ in 0..200 {
            mixer.live_last_melden(0.2);
        }
        assert_eq!(grenze(&mut mixer), modell + LIVE_ZUGABE_MAX);
        // Zwischen den Schwellen steht sie, auch nach einem ungültigen Messwert.
        for _ in 0..200 {
            mixer.live_last_melden(0.65);
        }
        for ungueltig in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            mixer.live_last_melden(ungueltig);
        }
        assert_eq!(grenze(&mut mixer), modell + LIVE_ZUGABE_MAX);
        // Ein einzelner Block über seiner Periode nimmt ein Viertel und sonst nichts.
        mixer.live_last_melden(1.3);
        assert_eq!(mixer.live_zugabe, LIVE_ZUGABE_MAX - LIVE_ZUGABE_MAX / 4);
        assert!(mixer.live_last < LAST_SINKT_AB, "{}", mixer.live_last);
        // Dauerhaft eng: zurück bis aufs Modell, nie darunter.
        for _ in 0..200 {
            mixer.live_last_melden(0.8);
        }
        assert_eq!(mixer.live_zugabe, 0);
        assert_eq!(grenze(&mut mixer), modell);
    }

    /// Ein Halt von Windows kostet keinen Ton, auch nicht in einem dichten Muster knapp unter der Schwelle: 65 ms Stillstand
    /// mitten im Block, dreimal in einer Sekunde, und die Zugabe bleibt ganz. Reihen sich solche Blöcke, ist es doch Last, und
    /// sie geht zurück.
    #[test]
    fn ein_halt_ist_keine_last() {
        for dicht in [0.4, 0.7, 0.74] {
            let mut mixer = Mixer::neu(48_000.0);
            mixer.enable_live_budget();
            mixer.live_luft_ein();
            for last in [0.4, dicht] {
                for _ in 0..200 {
                    mixer.live_last_melden(last);
                }
            }
            assert_eq!(mixer.live_zugabe, LIVE_ZUGABE_MAX);
            for _ in 0..3 {
                mixer.live_last_melden(dicht + 6.5);
                for _ in 0..30 {
                    mixer.live_last_melden(dicht);
                    assert_eq!(mixer.live_zugabe, LIVE_ZUGABE_MAX, "bei {dicht}");
                }
            }
            for _ in 0..20 {
                mixer.live_last_melden(6.5);
            }
            let rest = mixer.live_zugabe;
            assert!(rest < LIVE_ZUGABE_MAX / 4, "bei {dicht}: {rest}");
        }
    }

    /// 48 gehaltene Töne, mehr als das Kostenmodell trägt.
    #[test]
    fn mit_luft_bleiben_alle_toene_ohne_luft_nur_das_modell() {
        let bau = |luft: bool| {
            let mut mixer = Mixer::neu(48_000.0);
            mixer.sequenzer = Sequenzer::neu_mit_spuren(64, 48_000.0);
            mixer.enable_live_budget();
            if luft {
                mixer.live_luft_ein();
                for _ in 0..LIVE_ZUGABE_MAX {
                    mixer.live_last_melden(0.2);
                }
            }
            mixer.sequenzer.setze_stimmen_zahl(48);
            for i in 0..48 {
                let spur = Stimme::von_index(i);
                mixer.sequenzer.setze_klang(spur, Klangart::Pad);
                assert!(
                    mixer
                        .sequenzer
                        .starte_instanz(spur, NotenInstanzId::legacy(i), 48, 100, NotenDauer::Gate)
                        .is_some()
                );
            }
            mixer
        };
        let mut block = [0.0f32; 960];
        let mut eng = bau(false);
        eng.rendere(&mut block, 2);
        let modell = eng.live_grenze;
        assert!(modell < 48, "{modell}: sonst prüfte der Test nichts");
        assert_eq!(eng.live_voice_snapshot().0 as usize, modell);

        let mut frei = bau(true);
        for _ in 0..20 {
            frei.rendere(&mut block, 2);
        }
        assert_eq!(frei.live_voice_snapshot(), (48, 0), "kein Ton fehlt");
        for _ in 0..200 {
            frei.live_last_melden(0.8);
        }
        crate::haufenzaehler::nullen();
        frei.rendere(&mut block, 2);
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
        assert_eq!(frei.live_voice_snapshot().0 as usize, modell);
    }

    /// Ein Mixer im Livebetrieb mit sechzehn Kanälen, zwei Deck-Sequenzern (C und D) und dem globalen. `global` und
    /// `deck` richten ihre Sequenzer ein; alle laufen.
    fn zwei_decks(global: impl Fn(&mut Sequenzer), deck: impl Fn(&mut Sequenzer)) -> Mixer {
        decks_mit(&[2, 3], global, deck)
    }

    /// Wie [`zwei_decks`], mit Deck-Sequenzern auf den Kanälen `decks` (0 = A).
    fn decks_mit(
        decks: &[u8],
        global: impl Fn(&mut Sequenzer),
        deck: impl Fn(&mut Sequenzer),
    ) -> Mixer {
        let mut mixer = Mixer::neu(48_000.0);
        mixer.sequenzer = Sequenzer::neu_mit_spuren(64, 48_000.0);
        drop(mixer.befehl(AudioBefehl::KanaeleSetzen(16)));
        for &d in decks {
            drop(mixer.befehl(AudioBefehl::SeqDeckSetzen(
                DeckId::neu(d).unwrap(),
                Some(Box::new(Sequenzer::neu_mit_spuren(64, 48_000.0))),
            )));
        }
        mixer.enable_live_budget();
        mixer.sequenzer.setze_bpm(128.0);
        global(&mut mixer.sequenzer);
        mixer.sequenzer.starte();
        for seq in mixer.sequenzer_deck.iter_mut().flatten() {
            seq.setze_bpm(128.0);
            deck(seq);
            seq.starte();
        }
        mixer
    }

    /// Ein Schlagzeugmuster auf sechzehn Spuren — jede Spur auf jedem Sechzehntel, damit alle zugleich klingen.
    fn sechzehn_spuren_schlagzeug(seq: &mut Sequenzer) {
        use Klangart as K;
        let arten = [
            K::Kick,
            K::Snare,
            K::HiHat,
            K::Clap,
            K::Tom,
            K::Rim,
            K::Cowbell,
            K::MetalHat,
            K::Noise,
            K::Kick,
            K::Snare,
            K::HiHat,
            K::Tom,
            K::Clap,
            K::Rim,
            K::Noise,
        ];
        seq.setze_stimmen_zahl(16);
        for (i, art) in arten.into_iter().enumerate() {
            seq.setze_klang(Stimme::von_index(i), art);
            for schritt in 0..16 {
                seq.setze_schritt(Stimme::von_index(i), schritt, true);
            }
        }
    }

    /// Ein einzelner Sequenzer mit einem 16-Spur-Schlagzeug und wenigen Poly-Stimmen wird nie gekappt — das Schlagzeug
    /// samt metallischer HiHat zählt 17 Einheiten, dazu acht gehaltene Pad-Töne, zusammen 25. Nicht, wenn zwei
    /// Deck-Sequenzer eingebaut sind (stumm), nicht, wenn sie je eine eigene Kick spielen (27; die Grenze bei zwei
    /// wachen Deck-Sequenzern ist 29, mit Ohr 28), und nicht mit vier wachen Deck-Sequenzern (mit Ohr genau 25) —
    /// jeweils mit und ohne Ohr.
    #[test]
    fn sechzehn_spuren_und_poly_werden_nie_gekappt() {
        for ohr in [false, true] {
            assert!(
                live_grenze(2, quellen(ohr, 2), 48_000.0) >= 17 + 8 + 2,
                "die Grenze trägt das Muster samt Poly und zwei kleinen Decks (Ohr {ohr})"
            );
            assert!(
                live_grenze(4, quellen(ohr, 4), 48_000.0) >= 17 + 8,
                "die Grenze trägt das Muster samt Poly neben vier wachen Deck-Sequenzern (Ohr {ohr})"
            );
        }
        let poly = |seq: &mut Sequenzer| {
            sechzehn_spuren_schlagzeug(seq);
            seq.setze_stimmen_zahl(24);
            for i in 16..24 {
                seq.setze_klang(Stimme::von_index(i), Klangart::Pad);
                assert!(
                    seq.starte_instanz(
                        Stimme::von_index(i),
                        NotenInstanzId::legacy(i),
                        48 + i as u8,
                        100,
                        NotenDauer::Gate
                    )
                    .is_some()
                );
            }
        };
        let kleines_muster = |seq: &mut Sequenzer| {
            seq.setze_stimmen_zahl(1);
            seq.setze_klang(Stimme::von_index(0), Klangart::Kick);
            for schritt in [0, 4, 8, 12] {
                seq.setze_schritt(Stimme::von_index(0), schritt, true);
            }
        };
        for ohr in [false, true] {
            for (fall, wach, mut mixer) in [
                ("stumme Decks", 2, zwei_decks(poly, |_| {})),
                (
                    "Decks mit eigenem Muster",
                    2,
                    zwei_decks(poly, kleines_muster),
                ),
                (
                    "vier stumme Decks",
                    4,
                    decks_mit(&[0, 1, 2, 3], poly, |_| {}),
                ),
            ] {
                mixer.ear_sources.enabled = ohr;
                let mut block = [0.0f32; 960];
                let mut hoechste = 0;
                let mut spitze = 0.0f32;
                for _ in 0..200 {
                    mixer.rendere(&mut block, 2);
                    let (stimmen, klau) = mixer.live_voice_snapshot();
                    assert_eq!(
                        klau, 0,
                        "{fall}, Ohr {ohr}: gekappt bei {stimmen} Stimmen, Grenze {}",
                        mixer.live_grenze
                    );
                    hoechste = hoechste.max(stimmen as usize);
                    spitze = block.iter().fold(spitze, |p, x| p.max(x.abs()));
                }
                assert!(spitze > 0.01, "{fall}, Ohr {ohr}: es klingt");
                assert_eq!(
                    mixer.live_grenze,
                    live_grenze(wach, quellen(ohr, wach), 48_000.0),
                    "{fall}, Ohr {ohr}: die Grenze des Modells"
                );
                assert!(
                    hoechste > 17,
                    "{fall}, Ohr {ohr}: Kontrolle — eine Grenze von 17 hätte gekappt (höchstens {hoechste} gezählt)"
                );
            }
        }
    }

    /// Eine Stimme mehr: genau ein Klau, beim globalen. Und spielt Deck C drei Stimmen, während der globale die Grenze
    /// füllt, behält C alle drei: Abgeben muss, wer die meisten hat.
    #[test]
    fn klau_nur_ueber_der_grenze_und_beim_groessten() {
        let gehalten = |n: usize| {
            move |seq: &mut Sequenzer| {
                seq.setze_stimmen_zahl(64);
                for i in 0..n {
                    seq.setze_klang(Stimme::von_index(i), Klangart::Pad);
                    assert!(
                        seq.starte_instanz(
                            Stimme::von_index(i),
                            NotenInstanzId::legacy(i),
                            48,
                            100,
                            NotenDauer::Gate
                        )
                        .is_some()
                    );
                }
            }
        };
        // Zwei wache Kanalzüge (C und D führen Deck-Sequenzer, alle anderen stehen), Ohr aus.
        let g = live_grenze(2, 0, 48_000.0);
        let mut block = [0.0f32; 960];
        let mut genau = zwei_decks(gehalten(g), |_| {});
        for _ in 0..20 {
            genau.rendere(&mut block, 2);
        }
        assert_eq!(genau.live_grenze, g);
        assert_eq!(
            genau.live_voice_snapshot(),
            (g as u32, 0),
            "an der Grenze wird nichts abgegeben"
        );
        let mut eine_mehr = zwei_decks(gehalten(g + 1), |_| {});
        for _ in 0..20 {
            eine_mehr.rendere(&mut block, 2);
        }
        assert_eq!(
            eine_mehr.live_voice_snapshot(),
            (g as u32, 1),
            "eine Stimme über der Grenze: genau ein Klau"
        );
        let mut geteilt = zwei_decks(gehalten(g), gehalten(3));
        for _ in 0..20 {
            geteilt.rendere(&mut block, 2);
        }
        let c = geteilt.sequenzer_deck[2].as_ref().unwrap();
        assert_eq!(c.aktive_instanzstimmen(), 3, "Deck C behält alle drei");
        assert_eq!(
            geteilt.sequenzer.aktive_instanzstimmen(),
            g - 6,
            "der globale gibt die sechs Stimmen von C und D ab"
        );
        // Und der Einbau eines weiteren Deck-Sequenzers nimmt niemandem etwas, solange die Summe unter der Grenze
        // bleibt. Kontrolle: An der Grenze kostet derselbe Einbau genau die Einheiten, um die sie sinkt.
        let mut luft = zwei_decks(gehalten(g - 10), |_| {});
        let mut voll = zwei_decks(gehalten(g), |_| {});
        for m in [&mut luft, &mut voll] {
            for _ in 0..20 {
                m.rendere(&mut block, 2);
            }
            drop(m.befehl(AudioBefehl::SeqDeckSetzen(
                DeckId::neu(4).unwrap(),
                Some(Box::new(Sequenzer::neu_mit_spuren(64, 48_000.0))),
            )));
            m.sequenzer_deck[4].as_mut().unwrap().starte();
            for _ in 0..20 {
                m.rendere(&mut block, 2);
            }
        }
        let g3 = live_grenze(3, 0, 48_000.0);
        assert!(g3 < g, "ein wacher Kanal mehr senkt die Grenze");
        assert_eq!(
            luft.live_voice_snapshot(),
            ((g - 10) as u32, 0),
            "der Einbau stiehlt nicht"
        );
        assert_eq!(
            voll.live_voice_snapshot(),
            (g3 as u32, (g - g3) as u64),
            "an der Grenze kostet der Einbau genau die Einheiten, um die sie sinkt"
        );
    }

    /// * `raster272` — 17 × 16 Pad-Spuren, die alle auf 0/4/8/12 anschlagen: die Gesamtgrenze der Steuerseite, der
    ///   eigentliche Zulassungsfall.
    /// * `instanzen17x64` — 17 × 64 gehaltene Pad-Instanzen: Instanzen begrenzt nur der Pool.
    /// * `raster1088` — 17 × 64 Rasterspuren, die die Steuerseite nicht zulässt: gemeldet, ohne Urteil (der Stoß von
    ///   1088 Anschlägen in einem Frame).
    #[test]
    #[ignore = "Release-Messung: --release --ignored --nocapture --test-threads=1 livebudget_blockkosten"]
    fn livebudget_blockkosten() {
        use std::{hint::black_box, time::Instant};
        let mut worst_p99 = 0;
        let mut worst_fall = String::new();
        for (fall, instanzen, spuren, ohr, urteil) in [
            ("raster272", false, 16, false, true),
            ("raster272", false, 16, true, true),
            ("instanzen17x64", true, 64, false, true),
            ("instanzen17x64", true, 64, true, true),
            ("raster1088", false, 64, false, false),
        ] {
            let mut mixer = full_mixer_mit(instanzen, true, spuren);
            // Wie im Callback: Das Ohr misst jede Deck-Sequenzer-Quelle.
            mixer.ear_sources.enabled = ohr;
            let mut block = [0.0f32; 960];
            for _ in 0..20 {
                mixer.rendere(&mut block, 2);
            }
            let mut zeiten = Vec::with_capacity(256);
            let mut peak = 0.0f32;
            for _ in 0..256 {
                let start = Instant::now();
                mixer.rendere(black_box(&mut block), 2);
                zeiten.push(start.elapsed().as_nanos() as u64);
                peak = block.iter().fold(peak, |p, x| p.max(x.abs()));
                assert!(mixer.live_voice_snapshot().0 as usize <= mixer.live_grenze);
            }
            assert!(peak > 0.001);
            zeiten.sort_unstable();
            let mean = zeiten.iter().sum::<u64>() as f64 / 256.0;
            eprintln!(
                "LIVE_B fall={fall} ohr={ohr} urteil={urteil} sequenzer=17 grenze={} klau={} frames=480 rate=48000 blocks=256 mean_ns={mean:.0} p50_ns={} p99_ns={} max_ns={} mean_period_pct={:.3} p99_period_pct={:.3}",
                mixer.live_grenze,
                mixer.live_voice_snapshot().1,
                zeiten[128],
                zeiten[253],
                zeiten[255],
                mean / 100_000.0,
                zeiten[253] as f64 / 100_000.0
            );
            if urteil && zeiten[253] > worst_p99 {
                worst_p99 = zeiten[253];
                worst_fall = format!("{fall}, Ohr {ohr}");
            }
        }
        // Alle Fälle ausgeben, auch wenn schon der erste die Grenze reißt. Kein
        // bestes-von-N.
        assert!(
            worst_p99 <= 1_200_000,
            "p99 überschreitet das Budget des kleinsten Rechners: {worst_p99} ns ({worst_fall})"
        );
    }

    /// Misst einen Mixer 256 Blöcke zu 480 Frames (10 ms bei 48 kHz) nach 20 Einschwingblöcken. Gibt Mittel, p99
    /// (dritthöchster von 256) und Maximum in Nanosekunden zurück und schreibt eine Zeile `TEIL_B`.
    fn miss_bloecke(fall: &str, mixer: &mut Mixer) -> (f64, u64, u64) {
        use std::{hint::black_box, time::Instant};
        let mut block = [0.0f32; 960];
        for _ in 0..20 {
            mixer.rendere(&mut block, 2);
        }
        let mut zeiten = Vec::with_capacity(256);
        let mut spitze = 0.0f32;
        for _ in 0..256 {
            let start = Instant::now();
            mixer.rendere(black_box(&mut block), 2);
            zeiten.push(start.elapsed().as_nanos() as u64);
            spitze = block.iter().fold(spitze, |p, x| p.max(x.abs()));
        }
        zeiten.sort_unstable();
        let mittel = zeiten.iter().sum::<u64>() as f64 / 256.0;
        eprintln!(
            "TEIL_B fall={fall} frames=480 rate=48000 bloecke=256 mean_ns={mittel:.0} p50_ns={} p99_ns={} max_ns={} mean_pct={:.3} p99_pct={:.3} spitze={spitze:.3}",
            zeiten[128],
            zeiten[253],
            zeiten[255],
            mittel / 100_000.0,
            zeiten[253] as f64 / 100_000.0
        );
        (mittel, zeiten[253], zeiten[255])
    }

    /// Ein Mixer mit `kanaele` aktiven Kanälen; mit `deck_seqs` bekommt jeder Kanal einen laufenden Deck-Sequenzer.
    /// `besetze` richtet jeden Sequenzer (global zuerst) ein.
    fn aufbau(kanaele: u8, deck_seqs: bool, live: bool, besetze: impl Fn(&mut Sequenzer)) -> Mixer {
        let mut mixer = Mixer::neu(48_000.0);
        mixer.sequenzer = Sequenzer::neu_mit_spuren(64, 48_000.0);
        drop(mixer.befehl(AudioBefehl::KanaeleSetzen(kanaele)));
        if deck_seqs {
            for d in DeckId::alle().into_iter().take(usize::from(kanaele)) {
                drop(mixer.befehl(AudioBefehl::SeqDeckSetzen(
                    d,
                    Some(Box::new(Sequenzer::neu_mit_spuren(64, 48_000.0))),
                )));
            }
        }
        if live {
            mixer.enable_live_budget();
        }
        for seq in std::iter::once(&mut mixer.sequenzer)
            .chain(mixer.sequenzer_deck.iter_mut().flatten().map(Box::as_mut))
        {
            seq.setze_bpm(128.0);
            besetze(seq);
            seq.starte();
        }
        mixer
    }

    #[test]
    #[ignore = "Release-Messung: --release --ignored --nocapture --test-threads=1 kostenaufschluesselung"]
    fn kostenaufschluesselung() {
        use crate::audio::sequenzer::Klangart as K;
        let mut testton = Mixer::neu(48_000.0);
        drop(testton.befehl(AudioBefehl::KanaeleSetzen(16)));
        drop(testton.befehl(AudioBefehl::TestTon(true)));
        miss_bloecke("grundlast_testton_16kanaele", &mut testton);

        let mut decks = Mixer::neu(48_000.0);
        drop(decks.befehl(AudioBefehl::KanaeleSetzen(16)));
        for d in DeckId::alle() {
            let frames = 480_000;
            let samples: Vec<f32> = (0..frames * 2)
                .map(|n| 0.1 * (std::f32::consts::TAU * 220.0 * (n / 2) as f32 / 48_000.0).sin())
                .collect();
            let track = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
                samples.into_boxed_slice(),
                2,
                48_000,
                frames,
            ));
            drop(decks.befehl(AudioBefehl::DeckLade(d, track)));
            drop(decks.befehl(AudioBefehl::DeckPlay(d)));
        }
        miss_bloecke("decks16_sinus", &mut decks);

        // Das Ohr misst im Callback jede Deck-Sequenzer-Quelle je Frame: dieselben Fälle einmal mit eingeschalteter
        // Quellenmessung.
        let mut decks_ohr = Mixer::neu(48_000.0);
        decks_ohr.ear_sources.enabled = true;
        drop(decks_ohr.befehl(AudioBefehl::KanaeleSetzen(16)));
        drop(decks_ohr.befehl(AudioBefehl::TestTon(true)));
        miss_bloecke("grundlast_testton_16kanaele_ohr", &mut decks_ohr);
        miss_bloecke("laufend_ohne_stimme", &mut aufbau(16, true, true, |_| {}));
        let mut mit_ohr = aufbau(16, true, true, |_| {});
        mit_ohr.ear_sources.enabled = true;
        miss_bloecke("laufend_ohne_stimme_ohr", &mut mit_ohr);
        // Die Fälle mit je einer Stimme messen den Preis der Stimme.
        for (name, art) in [("kick", K::Kick), ("pad", K::Pad)] {
            miss_bloecke(
                &format!("je_eine_{name}_rasterstimme"),
                &mut aufbau(16, true, false, |seq| {
                    seq.setze_klang(Stimme::von_index(0), art);
                    for schritt in [0, 4, 8, 12] {
                        seq.setze_schritt(Stimme::von_index(0), schritt, true);
                    }
                }),
            );
        }
        miss_bloecke(
            "je_eine_pad_instanz",
            &mut aufbau(16, true, false, |seq| {
                seq.setze_klang(Stimme::von_index(0), K::Pad);
                let _ = seq.starte_instanz(
                    Stimme::von_index(0),
                    NotenInstanzId::legacy(0),
                    48,
                    100,
                    NotenDauer::Gate,
                );
            }),
        );
        let (leer, _, _) = miss_bloecke(
            "global_laufend_ohne_stimme",
            &mut aufbau(2, false, false, |_| {}),
        );
        for art in [
            K::Kick,
            K::Snare,
            K::HiHat,
            K::Bass,
            K::Sub,
            K::Acid,
            K::EPiano,
            K::Pad,
            K::Lead,
            K::Pluck,
            K::Clap,
            K::Tom,
            K::Rim,
            K::Cowbell,
            K::MetalHat,
            K::Noise,
        ] {
            let mut m = aufbau(2, false, false, |seq| {
                seq.setze_stimmen_zahl(16);
                for i in 0..16 {
                    seq.setze_klang(Stimme::von_index(i), art);
                    for schritt in 0..16 {
                        seq.setze_schritt(Stimme::von_index(i), schritt, true);
                    }
                }
            });
            let (mittel, p99, _) = miss_bloecke(&format!("global_16_raster_{art:?}"), &mut m);
            eprintln!(
                "STIMME_B art={art:?} mittel_je_stimme_ns={:.0} p99_je_stimme_ns={:.0}",
                (mittel - leer) / 16.0,
                (p99 as f64 - leer) / 16.0
            );
        }
        for art in [K::Pad, K::EPiano, K::Pluck, K::Lead, K::Bass] {
            let mut m = aufbau(2, false, false, |seq| {
                seq.setze_stimmen_zahl(16);
                for i in 0..16 {
                    seq.setze_klang(Stimme::von_index(i), art);
                    let _ = seq.starte_instanz(
                        Stimme::von_index(i),
                        NotenInstanzId::legacy(i),
                        48,
                        100,
                        NotenDauer::Gate,
                    );
                }
            });
            let (mittel, p99, _) = miss_bloecke(&format!("global_16_instanzen_{art:?}"), &mut m);
            eprintln!(
                "INSTANZ_B art={art:?} mittel_je_stimme_ns={:.0} p99_je_stimme_ns={:.0}",
                (mittel - leer) / 16.0,
                (p99 as f64 - leer) / 16.0
            );
        }
    }
}
