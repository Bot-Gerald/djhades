//! Die gemeinsame Leitung der Schleifeneffekte: ein Ring für beide Seiten mit wandernder Lesestelle, dazu der
//! Lesekopf, der zu einer neuen Zeit fährt statt zu springen.
//!
//! Gelöscht wird, ohne den Ring anzufassen. Echtzeit-Zone ab dem Bau: Indexrechnung mit Maske, kein Haufen, keine
//! Panik.

use super::bewegung::{PHASEN, Stuetzen, TAPS, kern};
use super::mixkern::beschrieben;

/// Die Annäherung des Kopfes, seine Trägheit, und wie schnell er dem Geschriebenen entgegen- und davonläuft (Frames je
/// Frame): Der Ton steigt höchstens eine Oktave und fällt höchstens gut eine.
const KOPF_S: f64 = 0.12;
const KOPF_TRAEGHEIT_S: f64 = 0.03;
const KOPF_VOR: f64 = -1.0;
const KOPF_ZURUECK: f64 = 0.6;

pub(super) struct Leitung {
    kern: &'static [Stuetzen; PHASEN + 1],
    /// Je Seite; die ersten [`TAPS`] Plätze stehen hinten noch einmal.
    ring: [Box<[f32]>; 2],
    maske: usize,
    kopf: usize,
    gueltig: usize,
    /// Frames in Folge, in denen nichts hineinkam.
    still: usize,
}

impl Leitung {
    /// Fasst mindestens `frames` und das Fenster des Lesekopfs. Allokiert.
    pub(super) fn neu(frames: usize) -> Self {
        let laenge = (frames + 128).next_power_of_two();
        let ring = || beschrieben(laenge + TAPS, 0.0f32).into_boxed_slice();
        Self {
            kern: kern(),
            ring: [ring(), ring()],
            maske: laenge - 1,
            kopf: 0,
            gueltig: 0,
            still: usize::MAX / 2,
        }
    }

    pub(super) fn leere(&mut self) {
        self.gueltig = 0;
    }

    pub(super) fn gueltig(&self) -> usize {
        self.gueltig
    }

    pub(super) fn still(&self) -> usize {
        self.still
    }

    /// Was `verzug` Frames hinter dem zuletzt geschriebenen steht (mindestens 3), zwischen den Frames gerechnet.
    #[inline]
    #[allow(
        clippy::needless_range_loop,
        reason = "drei gleich lange Felder nebeneinander"
    )]
    pub(super) fn lies(&self, verzug: f64) -> [f32; 2] {
        let ganz = verzug as usize;
        let stelle = (verzug - ganz as f64) as f32 * PHASEN as f32;
        let p = (stelle as usize).min(PHASEN - 1);
        let t = stelle - p as f32;
        let (Some(a), Some(b)) = (self.kern.get(p), self.kern.get(p + 1)) else {
            return [0.0; 2];
        };
        let mut w = [0.0f32; TAPS];
        for i in 0..TAPS {
            w[i] = a[i] + t * (b[i] - a[i]);
        }
        let vorbei = (ganz + 5).saturating_sub(self.gueltig);
        for g in w.iter_mut().take(vorbei) {
            *g = 0.0;
        }
        let anfang = self.kopf.wrapping_sub(ganz + 5) & self.maske;
        let mut aus = [0.0; 2];
        for (ziel, ring) in aus.iter_mut().zip(&self.ring) {
            let Some(x) = ring
                .get(anfang..anfang + TAPS)
                .and_then(|f| <&[f32; TAPS]>::try_from(f).ok())
            else {
                continue;
            };
            let mut s = [0.0f32; 4];
            for i in 0..4 {
                s[i] = w[i] * x[i] + w[i + 4] * x[i + 4];
            }
            *ziel = (s[0] + s[2]) + (s[1] + s[3]);
        }
        aus
    }

    #[inline]
    pub(super) fn vor(&self, frames: usize) -> [f32; 2] {
        let platz = self.kopf.wrapping_sub(frames) & self.maske;
        self.ring
            .each_ref()
            .map(|r| r.get(platz).copied().unwrap_or(0.0))
    }

    #[inline]
    pub(super) fn schreibe(&mut self, x: [f32; 2]) {
        let platz = self.kopf & self.maske;
        for (ring, wert) in self.ring.iter_mut().zip(x) {
            if let Some(z) = ring.get_mut(platz) {
                *z = wert;
            }
            if platz < TAPS
                && let Some(z) = ring.get_mut(self.maske + 1 + platz)
            {
                *z = wert;
            }
        }
        self.kopf = (platz + 1) & self.maske;
        self.gueltig = (self.gueltig + 1).min(self.maske);
        self.still = if x == [0.0; 2] {
            self.still.saturating_add(1)
        } else {
            0
        };
    }
}

/// Der Lesekopf: kritisch gedämpft zum Ziel, nie schneller als die Grenzen oben. Rechnet im Kontrolltakt.
pub(super) struct Lesekopf {
    ziel: f64,
    abstand: f64,
    tempo: f64,
    /// Kehrwert der Annäherung in Frames, Trägheit je Takt, Frames je Takt.
    naehe: f64,
    traegheit: f64,
    takt: f64,
}

impl Lesekopf {
    pub(super) fn neu(rate: f32, takt: u32) -> Self {
        let (rate, takt) = (f64::from(rate), f64::from(takt));
        Self {
            ziel: 0.0,
            abstand: 0.0,
            tempo: 0.0,
            naehe: 1.0 / (KOPF_S * rate),
            traegheit: 1.0 - (-takt / (KOPF_TRAEGHEIT_S * rate)).exp(),
            takt,
        }
    }

    /// Wohin er soll, in Frames; `sofort` steht er dort.
    pub(super) fn stelle(&mut self, ziel: f64, sofort: bool) {
        self.ziel = ziel;
        if sofort {
            self.abstand = ziel;
            self.tempo = 0.0;
        }
    }

    pub(super) fn abstand(&self) -> f64 {
        self.abstand
    }

    pub(super) fn steht(&self) -> bool {
        self.abstand == self.ziel
    }

    /// Ein Kontrolltakt weiter; heraus kommt der neue Abstand.
    pub(super) fn naechstes(&mut self) -> f64 {
        let soll = ((self.ziel - self.abstand) * self.naehe).clamp(KOPF_VOR, KOPF_ZURUECK);
        self.tempo += (soll - self.tempo) * self.traegheit;
        self.abstand += self.tempo * self.takt;
        if (self.ziel - self.abstand).abs() < 1.0e-3 && self.tempo.abs() < 1.0e-5 {
            self.abstand = self.ziel;
            self.tempo = 0.0;
        }
        self.abstand
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ganze Abstände geben genau den alten Frame, gebrochene einen Ton ohne Pegelverlust; Gelöschtes ist weg.
    #[test]
    fn leitung_liest_genau_und_vergisst_ohne_zu_schreiben() {
        let mut l = Leitung::neu(1_000);
        let ton = |n: f64| (n * 0.13).sin() as f32;
        for n in 0..3_000 {
            l.schreibe([ton(f64::from(n)), -ton(f64::from(n))]);
        }
        assert_eq!(l.vor(1)[0], ton(2_999.0));
        for verzug in [3.0, 10.25, 700.5, 999.75] {
            let [a, b] = l.lies(verzug);
            assert!((a - ton(2_999.0 - verzug)).abs() < 1.0e-3, "{verzug}");
            assert_eq!(a, -b);
        }
        l.leere();
        l.schreibe([1.0; 2]);
        assert_eq!(l.lies(20.0), [0.0; 2]);
        assert_eq!(l.gueltig(), 1);
    }

    #[test]
    fn lesekopf_faehrt_ohne_zu_springen_und_kommt_genau_an() {
        let mut k = Lesekopf::neu(48_000.0, 16);
        k.stelle(24_000.0, true);
        k.stelle(2_400.0, false);
        let (mut vor, mut takte) = (24_000.0, 0);
        while !k.steht() {
            let jetzt = k.naechstes();
            assert!((-16.0..=9.6).contains(&(jetzt - vor)), "{}", jetzt - vor);
            assert!(jetzt > 2_399.0, "schwingt nicht über");
            vor = jetzt;
            takte += 1;
        }
        assert!(
            takte < 48_000 * 3 / 16,
            "kommt in drei Sekunden an: {takte}"
        );
    }
}
