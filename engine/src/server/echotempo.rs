//! Das Echo eines Kanals rastet auf das Tempo seines Decks.
//!
//! ## Was hier passiert
//!
//! Der Insert-Slot eines Kanals bekommt seine Verzögerung als fertige Sekundenzahl in den
//! Callback — gerechnet aus `beats` und `bpm` im Steuer-Pfad, in
//! [`KanalEffektBericht::zu_befehl`].
//!
//! Dieser Wächter sieht periodisch nach und schickt den Befehl neu, wenn
//! sich die Zeit hörbar geändert hat.
//!
//! ## Warum ein Wächter und nicht ein Aufruf an jeder Tempostelle
//!
//! Weil es keine eine Tempostelle gibt. Ein Deck ändert sein klingendes Tempo über
//! `setPitch`, `syncTempo`, die Tempo-Kopplung, den Nudge, den Sync-Wächter, das Laden eines
//! Tracks, das Ende einer Analyse und die Tempoangabe von Hand — acht Stellen, von denen
//! jede neue Zeile eine neunte werden kann.

use crate::deck::DeckId;
use crate::server::protocol::EffektWahl;

/// Hundert Millisekunden, derselbe Takt wie der Sync-Wächter und der
/// Statusbericht. Schneller braucht es nicht: Das Tempo ändert sich durch
/// Nutzerhandlungen, und ein Zehntel Sekunde bis das Echo nachzieht hört
/// niemand — die Verzögerung selbst wird ja weich übergeblendet
/// (`Echo::setze_zeit` hält zwei Leseköpfe).
const WACHTAKT: std::time::Duration = std::time::Duration::from_millis(100);

/// Ab welcher Änderung der Zeit neu geschickt wird: 0,1 ms.
///
/// Nicht die BPM verglichen, sondern die Zahl, die tatsächlich in den
/// Callback geht. Eine BPM-Schwelle wäre für ein 1/16-Echo zu grob und für
/// ein Takt-Echo zu fein — dieselbe Größe zu vergleichen, die man setzt,
/// ist die einzige Schwelle ohne Bezugsrahmen-Problem.
const SCHWELLE_S: f64 = 0.0001;

/// Startet den Wächter als Hintergrundaufgabe.
pub fn starte_waechter(state: std::sync::Arc<super::AppState>) {
    tokio::spawn(async move {
        let mut takt = tokio::time::interval(WACHTAKT);
        // Bleibt der Task einmal zurueck, sollen die verpassten Takte nicht
        // nachgeholt werden — der Nachzug ist ein Vergleich mit dem Jetzt,
        // kein Ereignisstrom, den man aufholen koennte.
        takt.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            takt.tick().await;
            tick(&state);
        }
    });
}

/// Ein einzelner Durchgang. Getrennt, damit er ohne Uhr aufgerufen werden kann.
fn tick(state: &super::AppState) {
    super::effektfolgen::tempo_tick(state);
    // Nur die aktiven Kanäle. Ein Kanal jenseits der Grenze wird nicht gerechnet; ihm
    // einen Befehl zu schicken wäre Arbeit für ein Ergebnis, das niemand hört — und
    // der Ring hat Besseres zu tun.
    let aktive = state.aktive_kanaele();
    for deck in DeckId::alle().into_iter().take(aktive) {
        let alt = state.kanal_effekt(deck);
        // Ein umgangener Slot klingt nicht, und der Hall kennt keine Beats. Beide brauchen
        // kein Tempo — und ein Befehl an sie wäre ein Befehl, der nichts bewirkt.
        if alt.umgangen || alt.typ != EffektWahl::Echo {
            continue;
        }

        let (bezug, bpm) = state.echo_zeitbasis(deck);
        let bpm = bpm.clamp(20.0, 300.0);
        let alte_zeit = crate::audio::dsp_sekunden_aus_beats(alt.bpm, alt.beats);
        let neue_zeit = crate::audio::dsp_sekunden_aus_beats(bpm, alt.beats);
        // Der Bezug zählt mit: Fällt ein Deck vom eigenen Grid auf das
        // Gesamttempo zurück und trifft dabei zufällig dieselbe Zahl, hat
        // sich die Zeit nicht geändert — die Anzeige aber schon, und die
        // soll sagen, worauf sie sich bezieht.
        if bezug == alt.bpm_bezug && (neue_zeit - alte_zeit).abs() < SCHWELLE_S {
            continue;
        }

        let neu = crate::server::protocol::KanalEffektBericht {
            bpm,
            bpm_bezug: bezug,
            ..alt
        };
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            continue;
        };
        // Erst merken, wenn der Befehl wirklich im Ring liegt — sonst stünde
        // im Bericht ein Tempo, das nie geklungen hat, und der Wächter
        // fände beim nächsten Takt keinen Unterschied mehr. Dieselbe
        // Reihenfolge wie beim Sync-Wächter, aus demselben Grund.
        if audio.sende(neu.zu_befehl(deck)) {
            state.setze_kanal_echo_tempo(deck, bezug, bpm);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::protocol::{KanalEffektBericht, LoopbasisArt};

    /// Ob der Wächter bei diesem Unterschied neu schickt.
    ///
    /// Dieselbe Bedingung wie in `tick`, ohne `AppState` — geprüft wird die
    /// Entscheidung, nicht die Verdrahtung.
    fn zieht_nach(alt: &KanalEffektBericht, bezug: LoopbasisArt, bpm: f64) -> bool {
        if alt.umgangen || alt.typ != EffektWahl::Echo {
            return false;
        }
        let alte_zeit = crate::audio::dsp_sekunden_aus_beats(alt.bpm, alt.beats);
        let neue_zeit = crate::audio::dsp_sekunden_aus_beats(bpm, alt.beats);
        !(bezug == alt.bpm_bezug && (neue_zeit - alte_zeit).abs() < SCHWELLE_S)
    }

    fn echo(bpm: f64, beats: f64) -> KanalEffektBericht {
        KanalEffektBericht {
            umgangen: false,
            typ: EffektWahl::Echo,
            bpm,
            beats,
            bpm_bezug: LoopbasisArt::Grid,
            ..KanalEffektBericht::default()
        }
    }

    #[test]
    fn dasselbe_tempo_schickt_nichts() {
        assert!(!zieht_nach(&echo(128.0, 0.5), LoopbasisArt::Grid, 128.0));
    }

    #[test]
    fn ein_gezogener_pitch_schickt_neu() {
        // 128 auf 138,24 BPM sind +8 % — aus 234,4 ms werden 217,0.
        assert!(zieht_nach(&echo(128.0, 0.5), LoopbasisArt::Grid, 138.24));
    }

    #[test]
    fn ein_umgangener_slot_bleibt_in_ruhe() {
        let mut b = echo(128.0, 0.5);
        b.umgangen = true;
        assert!(!zieht_nach(&b, LoopbasisArt::Grid, 90.0));
    }

    #[test]
    fn der_hall_kennt_keine_beats_und_bleibt_in_ruhe() {
        let mut b = echo(128.0, 0.5);
        b.typ = EffektWahl::Hall;
        assert!(!zieht_nach(&b, LoopbasisArt::Grid, 90.0));
    }

    #[test]
    fn ein_gewechselter_bezug_schickt_neu_auch_bei_gleicher_zeit() {
        // Der Fall, den eine reine Zeitschwelle uebersieht: Das Deck
        // verliert sein Grid und faellt auf den Sequenzer zurueck, der
        // zufaellig dasselbe Tempo fuehrt. Die Zeit bleibt, die Anzeige
        // muss sich aendern.
        assert!(zieht_nach(
            &echo(128.0, 0.5),
            LoopbasisArt::Sequenzer,
            128.0
        ));
    }

    #[test]
    fn eine_winzige_abweichung_bleibt_unter_der_schwelle() {
        // 128,00 gegen 128,01 BPM sind bei einem Achtel 0,018 ms — weit
        // unter der Totzone des Echos selbst. Ohne diese Zeile schickte der
        // Waechter zehnmal je Sekunde einen Befehl, der nichts bewirkt.
        assert!(!zieht_nach(&echo(128.0, 0.5), LoopbasisArt::Grid, 128.01));
    }

    #[test]
    fn ein_langes_echo_merkt_kleinere_tempoaenderungen_als_ein_kurzes() {
        // Der Grund, warum die Schwelle an der Zeit haengt und nicht an der
        // BPM: Dieselbe Tempoaenderung wirkt sich auf ein Takt-Echo
        // achtmal staerker aus als auf ein Sechzehntel.
        let winzig = 0.02;
        assert!(!zieht_nach(
            &echo(128.0, 0.25),
            LoopbasisArt::Grid,
            128.0 + winzig
        ));
        assert!(zieht_nach(
            &echo(128.0, 4.0),
            LoopbasisArt::Grid,
            128.0 + winzig
        ));
    }
}
