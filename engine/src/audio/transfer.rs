//! Live-Abgriffe mit festem Vorrat; Steuerung nur durch den Ring.
//!
//! Echtzeit-Zone: `begin`, `capture` und `mix` laufen je Frame im Callback, `set`, `clear` und `forget` je Befehl.
//! Keine Allokation, kein Lock, keine Panik — jeder Index über `get`, jedes Schieben über `checked_shl`.
//!
//! Der Steuerpfad schickt den Befehl bei jeder Änderung der Quelle (`server/seq_transfer.rs`, `watch_source`, alle zwei
//! Sekunden). Wechselt sie, blendet die Route in [`BLENDE_S`] linear von der alten Summe zur neuen; der Anteil des
//! Abgriffs am Kanal (`gain`) bleibt dabei stehen.
use super::dsp::Glaetter;
use crate::deck::{DeckId, MAX_KANAELE};

const _: () = assert!(super::MAX_STIMMEN <= 64 && MAX_KANAELE <= 16);

const BLENDE_S: f32 = 0.010;

/// Das Bit einer Quelle in `sources`: `255` ist der globale Sequenzer (Bit 16), sonst der Index des Deck-Sequenzers.
/// Eine Quelle jenseits der Wortbreite hat kein Bit — sie wird nie gerechnet, statt ein fremdes Bit zu setzen.
#[inline]
fn quellbit(source: u8) -> u32 {
    let stelle = if source == 255 { 16 } else { u32::from(source) };
    1u32.checked_shl(stelle).unwrap_or(0)
}

/// Die Summe der Stimmen einer Maske.
///
/// Die Reihenfolge bleibt aufsteigend, die Summe ist darum Bit für Bit dieselbe.
#[inline]
fn stimmensumme(mask: u64, voices: &[f32; super::MAX_STIMMEN]) -> f32 {
    let mut sum = 0.0;
    let mut bits = mask;
    while bits != 0 {
        let i = bits.trailing_zeros() as usize;
        bits &= bits - 1;
        if let Some(voice) = voices.get(i) {
            sum += voice;
        }
    }
    sum
}

#[derive(Debug)]
struct Route {
    source: u8,
    mask: u64,
    /// Die Quelle, aus der gerade ausgeblendet wird. `alt_mask == 0` heisst: keine Blende.
    alt_source: u8,
    alt_mask: u64,
    /// Der Anteil der neuen Quelle in der Kreuzblende, 0 bis 1.
    blende: f32,
    wunsch: Option<(u8, u64)>,
    enabled: bool,
    gain: Glaetter,
    /// Die Quelle ist weg: Statt ihres Abgriffs gilt dieser gehaltene Wert, bis der Anteil unten ist
    /// ([`TransferTaps::quelle_weg`]). `None` heisst: Die Quelle wird gerechnet.
    gehalten: Option<f32>,
    /// Dasselbe für die ausblendende Quelle einer laufenden Kreuzblende.
    alt_gehalten: Option<f32>,
    /// Der zuletzt gemischte Wert der Quelle und der ausblendenden Quelle — das, was beim Wegfall gehalten wird.
    letzt: f32,
    letzt_alt: f32,
}

impl Route {
    /// Die Route ist weg: keine Maske, keine Blende, kein Wunsch, kein Anteil.
    fn vergiss(&mut self) {
        self.mask = 0;
        self.alt_mask = 0;
        self.blende = 1.0;
        self.wunsch = None;
        self.enabled = false;
        self.gain.setze_sofort(0.0);
        self.gehalten = None;
        self.alt_gehalten = None;
        self.letzt = 0.0;
        self.letzt_alt = 0.0;
    }

    /// Ob vom Abgriff dieser Route gerade etwas im Kanal liegt.
    fn hoerbar(&self) -> bool {
        self.mask != 0 && self.gain.wert() > 0.0
    }
}

#[derive(Debug)]
pub(super) struct TransferTaps {
    routes: [Route; MAX_KANAELE],
    values: [f32; MAX_KANAELE],
    /// Der Wert der ausblendenden Quelle je Ziel, solange eine Blende läuft.
    alt_values: [f32; MAX_KANAELE],
    targets: u16,
    sources: u32,
    /// Der Zuwachs der Kreuzblende je Frame, beim Bau aus der Abtastrate gerechnet.
    blend_step: f32,
    /// Nur Tests: `quelle_weg` ganz aus.
    #[cfg(test)]
    pub(super) quelle_weg_aus: bool,
}
impl TransferTaps {
    pub(super) fn new(rate: f32) -> Self {
        Self {
            routes: std::array::from_fn(|_| Route {
                source: 255,
                mask: 0,
                alt_source: 255,
                alt_mask: 0,
                blende: 1.0,
                wunsch: None,
                enabled: false,
                gain: Glaetter::neu(rate, 18.0, 0.0),
                gehalten: None,
                alt_gehalten: None,
                letzt: 0.0,
                letzt_alt: 0.0,
            }),
            values: [0.0; MAX_KANAELE],
            alt_values: [0.0; MAX_KANAELE],
            targets: 0,
            sources: 0,
            blend_step: 1.0 / (rate.max(1.0) * BLENDE_S),
            #[cfg(test)]
            quelle_weg_aus: false,
        }
    }
    pub(super) fn set(&mut self, source: u8, target: DeckId, mask: u64) {
        let Some(route) = self.routes.get_mut(target.index()) else {
            return;
        };
        if mask == 0 {
            // Aus: Der Anteil blendet aus, vergessen wird danach in `mix`.
            route.enabled = false;
            route.wunsch = None;
            route.gain.setze_ziel(0.0);
            if route.gain.wert() == 0.0 {
                route.vergiss();
            }
            self.reindex();
            return;
        }
        if !route.hoerbar() {
            // Nichts klingt: Die neue Quelle gilt sofort, und der Anteil blendet von null ein.
            route.source = source;
            route.mask = mask;
            route.alt_mask = 0;
            route.blende = 1.0;
            route.wunsch = None;
            route.gehalten = None;
            route.alt_gehalten = None;
        } else if route.alt_mask != 0 {
            // Eine Blende läuft: Der Wechsel wartet — oder entfällt, wenn er ihr (noch gerechnetes) Ziel ist.
            route.wunsch =
                if (source, mask) == (route.source, route.mask) && route.gehalten.is_none() {
                    None
                } else {
                    Some((source, mask))
                };
        } else if route.gehalten.is_some() || (source, mask) != (route.source, route.mask) {
            // Unter Ton: von der klingenden Summe zur neuen kreuzblenden.
            route.alt_source = route.source;
            route.alt_mask = route.mask;
            route.alt_gehalten = route.gehalten.take();
            route.letzt_alt = route.letzt;
            route.source = source;
            route.mask = mask;
            route.blende = 0.0;
        }
        route.enabled = true;
        route.gain.setze_ziel(1.0);
        self.reindex();
    }
    fn reindex(&mut self) {
        self.targets = 0;
        self.sources = 0;
        for (i, r) in self.routes.iter().enumerate() {
            if r.mask != 0 {
                self.targets |= 1u16.checked_shl(i as u32).unwrap_or(0);
                if r.gehalten.is_none() {
                    self.sources |= quellbit(r.source);
                }
                if r.alt_mask != 0 && r.alt_gehalten.is_none() {
                    // Auch die ausblendende Quelle wird gerechnet, solange die Blende läuft.
                    self.sources |= quellbit(r.alt_source);
                }
            }
        }
    }
    pub(super) fn forget(&mut self, target: DeckId) {
        if let Some(r) = self.routes.get_mut(target.index()) {
            r.vergiss();
        }
        self.reindex();
    }
    /// Jede Route, die aus ihr liest, hält ihren zuletzt gemischten Wert und blendet über ihren Anteil aus — der
    /// Zielkanal kehrt im selben Maß zu seinem Original zurück, statt in einem Frame von der Stimmensumme auf null zu
    /// springen. Danach vergisst `mix` die Route; der Mixer findet wieder in die Ruhe. Kreuzblendet eine Route gerade
    /// AUS dieser Quelle, wird nur deren Anteil gehalten und die Blende läuft zu Ende.
    pub(super) fn quelle_weg(&mut self, source: u8) {
        #[cfg(test)]
        if self.quelle_weg_aus {
            return;
        }
        let mut geaendert = false;
        for r in self.routes.iter_mut() {
            if r.mask == 0 {
                continue;
            }
            if r.wunsch.is_some_and(|(s, _)| s == source) {
                r.wunsch = None;
            }
            if r.alt_mask != 0 && r.alt_gehalten.is_none() && r.alt_source == source {
                r.alt_gehalten = Some(r.letzt_alt);
                geaendert = true;
            }
            if r.gehalten.is_none() && r.source == source {
                if r.hoerbar() {
                    r.gehalten = Some(r.letzt);
                    r.enabled = false;
                    r.gain.setze_ziel(0.0);
                } else {
                    r.vergiss();
                }
                geaendert = true;
            }
        }
        if geaendert {
            self.reindex();
        }
    }
    pub(super) fn clear(&mut self, target: DeckId) {
        self.set(255, target, 0);
    }
    pub(super) fn needs(&self, source: u8) -> bool {
        self.sources & quellbit(source) != 0
    }
    pub(super) fn active(&self, target: usize) -> bool {
        target < MAX_KANAELE && self.targets & 1u16.checked_shl(target as u32).unwrap_or(0) != 0
    }
    pub(super) fn idle(&self) -> bool {
        self.targets == 0
    }
    /// Ob [`TransferTaps::mix`] für den Kanal `target` seinen Eingang unverändert zurückgäbe (keine Route, oder eine
    /// leere).
    pub(super) fn route_leer(&self, target: usize) -> bool {
        self.routes.get(target).is_none_or(|r| r.mask == 0)
    }
    pub(super) fn begin(&mut self) {
        if self.targets != 0 {
            self.values.fill(0.0);
            self.alt_values.fill(0.0);
        }
    }
    pub(super) fn capture(&mut self, source: u8, voices: &[f32; super::MAX_STIMMEN], gain: f32) {
        if !self.needs(source) {
            return;
        }
        for ((route, value), alt) in self
            .routes
            .iter()
            .zip(self.values.iter_mut())
            .zip(self.alt_values.iter_mut())
        {
            if route.mask == 0 {
                continue;
            }
            if route.source == source {
                *value = stimmensumme(route.mask, voices) * gain;
            }
            if route.alt_mask != 0 && route.alt_source == source {
                *alt = stimmensumme(route.alt_mask, voices) * gain;
            }
        }
    }
    pub(super) fn mix(&mut self, target: usize, original: (f32, f32)) -> (f32, f32) {
        let step = self.blend_step;
        let (Some(route), Some(&neu), Some(&alt)) = (
            self.routes.get_mut(target),
            self.values.get(target),
            self.alt_values.get(target),
        ) else {
            return original;
        };
        if route.mask == 0 {
            return original;
        }
        // Eine weggefallene Quelle liefert ihren gehaltenen Wert.
        let neu = route.gehalten.unwrap_or(neu);
        route.letzt = neu;
        let gain = route.gain.naechstes();
        let mut neu_ordnen = false;
        let summe = if route.alt_mask == 0 {
            neu
        } else {
            let alt = route.alt_gehalten.unwrap_or(alt);
            route.letzt_alt = alt;
            // Erst der Wert mit dem Anteil dieses Frames, dann der Schritt: Der erste Frame der Blende ist rein alt.
            let anteil = route.blende;
            let wert = alt + anteil * (neu - alt);
            route.blende = (route.blende + step).min(1.0);
            if route.blende >= 1.0 {
                route.alt_mask = 0;
                route.alt_gehalten = None;
                if let Some((s, m)) = route.wunsch.take() {
                    // Die nächste Blende beginnt beim jetzt rein klingenden (oder gehaltenen) Stand.
                    route.alt_source = route.source;
                    route.alt_mask = route.mask;
                    route.alt_gehalten = route.gehalten.take();
                    route.letzt_alt = route.letzt;
                    route.source = s;
                    route.mask = m;
                    route.blende = 0.0;
                }
                neu_ordnen = true;
            }
            wert
        };
        let value = summe * gain;
        if !route.enabled && route.gain.ruht() {
            route.vergiss();
            neu_ordnen = true;
        }
        if neu_ordnen {
            self.reindex();
        }
        (
            original.0 * (1.0 - gain) + value,
            original.1 * (1.0 - gain) + value,
        )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn einzelstimme_folgt_live_ohne_die_anderen_stimmen_zu_aendern() {
        let mut taps = TransferTaps::new(48_000.0);
        taps.set(255, DeckId::B, 2);
        let mut voices = [0.0; crate::audio::MAX_STIMMEN];
        voices[0] = 0.75;
        voices[1] = 0.25;
        for _ in 0..48_000 {
            taps.begin();
            taps.capture(255, &voices, 1.0);
            let _ = taps.mix(1, (0.0, 0.0));
        }
        assert!((taps.mix(1, (0.0, 0.0)).0 - 0.25).abs() < 1e-5);
        voices[1] = -0.4;
        taps.begin();
        taps.capture(255, &voices, 1.0);
        assert!((taps.mix(1, (0.0, 0.0)).0 + 0.4).abs() < 1e-5);
        assert_eq!(voices[0], 0.75);
        taps.clear(DeckId::B);
        for _ in 0..48_000 {
            let _ = taps.mix(1, (0.0, 0.0));
        }
        assert!(taps.idle());
    }

    /// Zwei Stimmen, die sich am Wechselzeitpunkt um die volle Amplitude unterscheiden.
    fn stimmen(frame: usize) -> [f32; crate::audio::MAX_STIMMEN] {
        let phase = std::f32::consts::TAU * 110.0 * frame as f32 / 48_000.0;
        let mut v = [0.0; crate::audio::MAX_STIMMEN];
        v[0] = phase.sin();
        v[1] = -0.8 * phase.sin();
        v[63] = 0.3 * (1.7 * phase).cos();
        v
    }

    /// Ein Wechsel unter Ton springt nicht — weder ein Maskenwechsel noch ein Quellwechsel noch drei Wechsel
    /// kurz hintereinander.
    #[test]
    fn masken_und_quellwechsel_unter_ton_springen_nicht() {
        const SCHWELLE: f32 = 0.05;
        let mut taps = TransferTaps::new(48_000.0);
        taps.set(255, DeckId::B, 0b1);
        let mut vorher = 0.0f32;
        let mut groesster = 0.0f32;
        let mut gegenprobe = 0.0f32;
        // Der Deck-Sequenzer C liefert eine dritte, wieder andere Summe.
        let deck_c = |frame: usize| {
            let mut v = stimmen(frame);
            v[0] = 0.5 * v[63];
            v
        };
        for frame in 0..48_000usize {
            // Bei 24 000 Frames stehen genau 55 Perioden zu 110 Hz; 109 Frames später (eine Viertelperiode) steht der
            // Sinus auf 1. Dort unterscheiden sich Stimme 0 (1,0) und Stimme 1 (−0,8) am stärksten.
            match frame {
                24_109 => {
                    let v = stimmen(frame);
                    gegenprobe = (v[0] - v[1]).abs();
                    taps.set(255, DeckId::B, 0b10);
                }
                // Drei Wechsel in einer Blende: der letzte gewinnt, ohne Sprung.
                30_000 => taps.set(2, DeckId::B, 0b1),
                30_010 => taps.set(255, DeckId::B, 1 << 63),
                30_020 => taps.set(255, DeckId::B, 0b11),
                _ => {}
            }
            taps.begin();
            taps.capture(255, &stimmen(frame), 1.0);
            taps.capture(2, &deck_c(frame), 1.0);
            let y = taps.mix(1, (0.0, 0.0)).0;
            if frame > 4_800 {
                groesster = groesster.max((y - vorher).abs());
            }
            vorher = y;
        }
        assert!(
            gegenprobe > 1.5,
            "Kontrolle: alte und neue Summe liegen nur {gegenprobe} auseinander"
        );
        assert!(
            groesster < SCHWELLE,
            "grösster Schritt {groesster} über {SCHWELLE}"
        );
        // Am Ende klingt der letzte Wunsch: Stimme 0 plus Stimme 1 des globalen Sequenzers.
        let v = stimmen(48_000);
        taps.begin();
        taps.capture(255, &v, 1.0);
        taps.capture(2, &deck_c(48_000), 1.0);
        let y = taps.mix(1, (0.0, 0.0)).0;
        assert!(
            (y - (v[0] + v[1])).abs() < 1e-5,
            "{y} statt {}",
            v[0] + v[1]
        );
        assert!(
            !taps.needs(2),
            "Deck C ist nach der Blende keine Quelle mehr"
        );
    }

    #[test]
    fn summe_ueber_gesetzte_bits_ist_bitgleich_zur_vollen_schleife() {
        let mut zufall = 0x2545_f491_4f6c_dd1du64;
        for _ in 0..2_000 {
            zufall ^= zufall << 13;
            zufall ^= zufall >> 7;
            zufall ^= zufall << 17;
            let mask = zufall;
            let mut v = [0.0f32; crate::audio::MAX_STIMMEN];
            for (i, x) in v.iter_mut().enumerate() {
                *x = ((mask.rotate_left(i as u32) & 0xffff) as f32 / 65_536.0 - 0.5) * 1.7;
            }
            let mut voll = 0.0f32;
            for (i, voice) in v.iter().enumerate() {
                if mask & (1u64 << i) != 0 {
                    voll += voice;
                }
            }
            assert_eq!(stimmensumme(mask, &v).to_bits(), voll.to_bits());
        }
        assert_eq!(stimmensumme(0, &[1.0; crate::audio::MAX_STIMMEN]), 0.0);
    }

    /// Eine Quelle ausserhalb der Wortbreite setzt kein Bit und panikt nicht.
    #[test]
    fn abgeschaltete_route_verlaesst_ziele_und_quellen() {
        let mut taps = TransferTaps::new(48_000.0);
        taps.set(3, DeckId::B, 0b1);
        assert!(taps.active(1) && taps.needs(3));
        taps.clear(DeckId::B);
        assert!(
            taps.idle() && !taps.active(1) && !taps.needs(3),
            "eine Route, die nie klang, ist sofort vergessen"
        );

        let mut voices = [0.0; crate::audio::MAX_STIMMEN];
        voices[0] = 0.5;
        taps.set(255, DeckId::B, 0b1);
        for _ in 0..4_800 {
            taps.begin();
            taps.capture(255, &voices, 1.0);
            let _ = taps.mix(1, (0.0, 0.0));
        }
        taps.clear(DeckId::B);
        assert!(taps.active(1), "die klingende Route blendet erst aus");
        let mut frames = 0;
        while !taps.idle() && frames < 48_000 {
            taps.begin();
            taps.capture(255, &voices, 1.0);
            let _ = taps.mix(1, (0.0, 0.0));
            frames += 1;
        }
        assert!(
            taps.idle() && !taps.needs(255),
            "nach {frames} Frames noch aktiv"
        );
        assert!(frames < 24_000, "Ausblende zu lang: {frames} Frames");

        let deck_c = DeckId::neu(2).expect("Deck C gibt es");
        taps.set(200, deck_c, 0b1);
        assert!(
            !taps.needs(200),
            "eine Quelle jenseits der Wortbreite hat kein Bit"
        );
    }

    /// Eine Route C → B klingt mit 0,3 über einem Original von 0,05. Mit [`TransferTaps::quelle_weg`] bleibt jeder Schritt
    /// am Ausgang unter 0,05, die Route endet, und B gibt wieder sein Original. Kontrolle (`quelle_weg_aus`): Der Ausgang
    /// springt in einem Frame um die volle Summe, und die Route endet nie.
    #[test]
    fn weggefallene_quelle_haelt_ihren_wert_und_blendet_aus() {
        const ORIGINAL: f32 = 0.05;
        let mut c = [0.0; crate::audio::MAX_STIMMEN];
        c[0] = 0.3;
        let mut global = [0.0; crate::audio::MAX_STIMMEN];
        global[0] = -0.2;
        for gegenprobe in [false, true] {
            let mut taps = TransferTaps::new(48_000.0);
            taps.quelle_weg_aus = gegenprobe;
            taps.set(2, DeckId::B, 0b1);
            let mut y = 0.0f32;
            for _ in 0..9_600 {
                taps.begin();
                taps.capture(2, &c, 1.0);
                y = taps.mix(1, (ORIGINAL, ORIGINAL)).0;
            }
            assert!((y - 0.3).abs() < 1e-3, "die Route klingt: {y}");
            taps.quelle_weg(2);
            let mut groesster = 0.0f32;
            let mut frames = 0;
            while !taps.idle() && frames < 48_000 {
                taps.begin();
                let neu = taps.mix(1, (ORIGINAL, ORIGINAL)).0;
                groesster = groesster.max((neu - y).abs());
                y = neu;
                frames += 1;
            }
            if gegenprobe {
                assert!(
                    groesster > 0.2,
                    "Kontrolle: ohne quelle_weg springt B nur um {groesster}"
                );
                assert!(!taps.idle(), "Kontrolle: die stumme Route bleibt für immer");
            } else {
                assert!(groesster < 0.05, "grösster Schritt {groesster}");
                assert!(
                    taps.idle() && !taps.needs(2),
                    "nach {frames} Frames noch aktiv"
                );
                assert!(frames < 24_000, "Ausblende zu lang: {frames} Frames");
                assert_eq!(
                    taps.mix(1, (ORIGINAL, ORIGINAL)).0,
                    ORIGINAL,
                    "B gibt wieder sein Original"
                );
            }

            // Kreuzblende AUS der Quelle, die wegfällt.
            let mut taps = TransferTaps::new(48_000.0);
            taps.quelle_weg_aus = gegenprobe;
            taps.set(2, DeckId::B, 0b1);
            for _ in 0..9_600 {
                taps.begin();
                taps.capture(2, &c, 1.0);
                taps.capture(255, &global, 1.0);
                let _ = taps.mix(1, (0.0, 0.0));
            }
            taps.set(255, DeckId::B, 0b1);
            taps.begin();
            taps.capture(2, &c, 1.0);
            taps.capture(255, &global, 1.0);
            y = taps.mix(1, (0.0, 0.0)).0;
            taps.quelle_weg(2);
            let mut groesster = 0.0f32;
            for _ in 0..4_800 {
                taps.begin();
                taps.capture(255, &global, 1.0);
                let neu = taps.mix(1, (0.0, 0.0)).0;
                groesster = groesster.max((neu - y).abs());
                y = neu;
            }
            if gegenprobe {
                assert!(
                    groesster > 0.2,
                    "Kontrolle: ohne Halten fällt der alte Anteil nur um {groesster}"
                );
            } else {
                assert!(groesster < 0.05, "grösster Schritt {groesster}");
                assert!((y + 0.2).abs() < 1e-5, "die neue Quelle klingt: {y}");
                assert!(
                    taps.needs(255) && !taps.needs(2) && !taps.idle(),
                    "die Route liest nur noch die neue Quelle"
                );
            }
        }
    }
}
