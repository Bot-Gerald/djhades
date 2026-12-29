//! Wer den Ton rechnet, den der Ausgang spielt: der Callback samt seiner Buchführung.
//!
//! Beide Wege zum Gerät, der eigene ([`super::ausgang`]) und der über die Tonkiste, rufen dasselbe [`Tonwerk`]. Alles außer
//! [`Tonwerk::neu`] läuft im Tonfaden: rechnen und Atomics setzen, sonst nichts.

use std::sync::Arc;
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

use super::ausgang::{Befund, Tonquelle};
use super::callback::AudioCallback;
use super::streamwache;
use super::telemetrie::Telemetrie;

pub(super) struct Tonwerk {
    callback: AudioCallback,
    telemetrie: Arc<Telemetrie>,
    /// Kopfhörer oder Booth hängen an einem eigenen Gerät. Die Brücke dorthin rechnet mit gleichmäßigem Zulauf, und beim
    /// Vorhören zählt der Abstand zur Anlage: Der Vorrat bleibt klein.
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    zweiter_ausgang: bool,
    stillstand: Option<Stillstand>,
}

impl Tonwerk {
    pub(super) fn neu(
        callback: AudioCallback,
        telemetrie: Arc<Telemetrie>,
        zweiter_ausgang: bool,
    ) -> Self {
        Self {
            callback,
            telemetrie,
            zweiter_ausgang,
            stillstand: Stillstand::aus_der_umgebung(),
        }
    }
}

impl Tonquelle for Tonwerk {
    fn rechne(&mut self, block: &mut [f32], latenz: Duration) {
        self.telemetrie.ausgabelatenz_us.store(
            latenz.as_micros().min(u128::from(u32::MAX)) as u32,
            Ordering::Relaxed,
        );
        self.callback.fuelle(block);
        if let Some(s) = &mut self.stillstand {
            s.halte();
        }
    }

    fn bereit(&mut self) -> bool {
        self.callback.plan_reicht()
    }

    fn umstand(&self) -> (u32, bool) {
        (
            self.telemetrie.vorsorge.load(Ordering::Relaxed),
            self.zweiter_ausgang || self.callback.mithoert(),
        )
    }

    fn gesehen(&mut self, befund: Befund) {
        self.telemetrie.takt.melde_fuellstand(befund);
    }

    fn block_fertig(&mut self, dauer_ns: u64, gerechnet_ns: u64) {
        self.telemetrie.takt.melde_halt(dauer_ns, gerechnet_ns);
    }

    fn abgerissen(&mut self, code: i32) {
        self.telemetrie.abriss.store(code, Ordering::Relaxed);
        streamwache::melde_master(&self.telemetrie, cpal::ErrorKind::StreamInvalidated);
    }
}

/// Der Prüfschalter `HADES_PRUEF_STILLSTAND=65/2000`: Alle 2000 ms bleibt der Tonfaden 65 ms lang stehen, als hätte Windows ihn
/// angehalten. Wirkt wie alle Prüfschalter nur in einer stummen Engine.
struct Stillstand {
    dauer: Duration,
    abstand: Duration,
    zuletzt: Instant,
}

impl Stillstand {
    fn aus_der_umgebung() -> Option<Self> {
        let text = crate::ressourcen::pruefschalter::wert("HADES_PRUEF_STILLSTAND")?;
        let (dauer, abstand) = lies_stillstand(&text)?;
        Some(Self {
            dauer,
            abstand,
            zuletzt: Instant::now(),
        })
    }

    fn halte(&mut self) {
        let beginn = Instant::now();
        if beginn.saturating_duration_since(self.zuletzt) < self.abstand {
            return;
        }
        self.zuletzt = beginn;
        while beginn.elapsed() < self.dauer {
            std::hint::spin_loop();
        }
    }
}

/// `dauer/abstand` in Millisekunden, der Halt kürzer als sein Abstand und beide unter einer Minute.
fn lies_stillstand(text: &str) -> Option<(Duration, Duration)> {
    let (dauer, abstand) = text.split_once('/')?;
    let dauer: u64 = dauer.trim().parse().ok()?;
    let abstand: u64 = abstand.trim().parse().ok()?;
    (dauer > 0 && dauer < abstand && abstand <= 60_000)
        .then(|| (Duration::from_millis(dauer), Duration::from_millis(abstand)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_stillstand_braucht_zwei_brauchbare_zahlen() {
        let ms = Duration::from_millis;
        assert_eq!(lies_stillstand("65/2000"), Some((ms(65), ms(2000))));
        assert_eq!(lies_stillstand(" 65 / 2000 "), Some((ms(65), ms(2000))));
        for kaputt in ["", "65", "0/2000", "65/65", "65/70000", "-5/2000", "a/b"] {
            assert_eq!(lies_stillstand(kaputt), None, "{kaputt:?}");
        }
    }
}
