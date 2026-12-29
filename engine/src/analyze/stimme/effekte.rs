//! Was nach dem Kern kommt: Zischlautbremse, Farbe, Taktschnipsel, Sog, Doppler, Spitzenschutz. Alles offline.

use super::kern::Silbe;
use super::wahl::{Farbe, Stimmwahl};
use crate::audio::dsp::Clubhall;

/// Vierpunkt-Lesen (kubisch) an gebrochener Stelle; ausserhalb still.
fn lies(x: &[f32], ort: f64) -> f32 {
    let i = ort.floor();
    let e = (ort - i) as f32;
    let i = i as i64;
    let g = |k: i64| {
        usize::try_from(k)
            .ok()
            .and_then(|k| x.get(k))
            .copied()
            .unwrap_or(0.0)
    };
    let (a, b, c, d) = (g(i - 1), g(i), g(i + 1), g(i + 2));
    b + 0.5 * e * (c - a + e * (2.0 * a - 5.0 * b + 4.0 * c - d + e * (3.0 * (b - c) + d - a)))
}

/// Bremst Zischlaute: Das Band über 5 kHz wird leiser, sobald es gegen die Stimme darunter heraussticht.
/// Verhältnis statt Schwelle, darum wirkt sie bei leisen wie bei lauten Aufnahmen gleich.
pub fn zischbremse(l: &mut [f32], r: &mut [f32], fs: f32, staerke: f32) {
    let g = (std::f32::consts::PI * (5_000.0 / fs).min(0.45)).tan();
    let a = g / (1.0 + g);
    let (mut zl, mut zr) = ([0.0f32; 2], [0.0f32; 2]);
    let (schnell, langsam) = (
        1.0 - (-1.0 / (0.0008 * fs)).exp(),
        1.0 - (-1.0 / (0.045 * fs)).exp(),
    );
    let lang = 1.0 - (-1.0 / (0.25 * fs)).exp();
    let (mut zisch, mut koerper) = (0.0f32, 1e-8f32);
    // Erlaubtes Verhältnis Höhen zu Körper: streng bei voller Stärke.
    let erlaubt = 10f32.powf((-6.0 - 14.0 * staerke) / 10.0);
    let tiefe = 10f32.powf(-(4.0 + 14.0 * staerke) / 20.0);
    let mut gain = 1.0f32;
    // Zwei einpolige Tiefpässe hintereinander: Tief + Hoch ergibt immer genau das Original.
    let teile = |x: f32, z: &mut [f32; 2]| {
        let v = (x - z[0]) * a;
        let t = v + z[0];
        z[0] = t + v;
        let v = (t - z[1]) * a;
        let t = v + z[1];
        z[1] = t + v;
        (t, x - t)
    };
    for (x, y) in l.iter_mut().zip(r.iter_mut()) {
        let (tl, hl) = teile(*x, &mut zl);
        let (tr, hr) = teile(*y, &mut zr);
        let (h, t) = (hl * hl + hr * hr, tl * tl + tr * tr);
        zisch += (if h > zisch { schnell } else { langsam }) * (h - zisch);
        koerper += (if t > koerper { langsam } else { lang }) * (t - koerper);
        let zuviel = zisch / (koerper * erlaubt + 1e-9);
        let ziel = if zuviel > 1.0 {
            zuviel.powf(-0.5).max(tiefe)
        } else {
            1.0
        };
        gain += (if ziel < gain { schnell } else { langsam * 1.5 }) * (ziel - gain);
        *x = tl + hl * gain;
        *y = tr + hr * gain;
    }
}

/// Taktschnipsel: In den gewählten Sechzehnteln läuft nicht die Aufnahme weiter, sondern ihr Schnipsel vom Anfang der Reihe.
pub fn schnipsel(l: &mut [f32], r: &mut [f32], fs: f32, wahl: &Stimmwahl, silben: &[Silbe]) {
    let takt = wahl.takt_s() * f64::from(fs);
    let sechzehntel = takt / 16.0;
    let laenge = takt / f64::from(wahl.schnipsel_raster);
    let (ql, qr) = (l.to_vec(), r.to_vec());
    // Erster Schritt vor dem Bereich, damit eine laufende Reihe am Clipanfang mitzählt.
    let erster = (wahl.takt * 16.0).floor() as i64;
    let ort = |schritt: i64| (schritt as f64 / 16.0 - wahl.takt) * takt;
    let an = |schritt: i64| wahl.schnipsel[schritt.rem_euclid(16) as usize];
    let blende = (0.003 * f64::from(fs)).min(laenge * 0.2).max(1.0);
    let mut schritt = erster;
    while ort(schritt) < l.len() as f64 {
        if !an(schritt) {
            schritt += 1;
            continue;
        }
        let von = ort(schritt);
        let mut bis_schritt = schritt + 1;
        // Eine Reihe endet spätestens nach einem Takt, sonst stünde bei 16 Haken das ganze Stück.
        while an(bis_schritt) && bis_schritt - schritt < 16 {
            bis_schritt += 1;
        }
        let bis = ort(bis_schritt);
        let quelle = if wahl.schnipsel_silbe {
            silbenanfang(silben, von, laenge, takt)
        } else {
            von
        };
        let wiederholungen = ((bis - von) / laenge).ceil() as i64;
        for n in 0..wiederholungen {
            let anfang = von + n as f64 * laenge;
            let ende = (anfang + laenge).min(bis);
            let offen = (ende - anfang) * f64::from(wahl.schnipsel_tor);
            let steigen =
                f64::from(wahl.schnipsel_treppe) * n as f64 * laenge / (4.0 * sechzehntel);
            let tempo = (steigen / 12.0).exp2();
            let (a, e) = (
                anfang.ceil().max(0.0) as usize,
                (ende.ceil().max(0.0) as usize).min(l.len()),
            );
            for i in a..e {
                let d = i as f64 - anfang;
                let auf = (d / blende).min(1.0);
                let zu = ((offen - d) / blende).clamp(0.0, 1.0);
                let h = (auf.min(zu) * std::f64::consts::FRAC_PI_2).sin().powi(2) as f32;
                let q = quelle + d * tempo;
                l[i] = lies(&ql, q) * h;
                r[i] = lies(&qr, q) * h;
            }
        }
        // Rückkehr in die Aufnahme ohne Knack.
        let e = bis.ceil().max(0.0) as usize;
        for i in e..(e + blende as usize).min(l.len()) {
            let h = ((i as f64 - bis) / blende).clamp(0.0, 1.0) as f32;
            l[i] *= h;
            r[i] *= h;
        }
        // Und hinein: das letzte Stück davor blendet aus.
        let s = von.max(0.0) as usize;
        for i in s.saturating_sub(blende as usize)..s.min(l.len()) {
            let h = ((von - i as f64) / blende).clamp(0.0, 1.0) as f32;
            l[i] *= h;
            r[i] *= h;
        }
        schritt = bis_schritt;
    }
}

/// Der Silbenanfang, der zu diesem Schlag gehört: der eben gesungene, sonst der nächste. Ohne Silbe der Schlag selbst —
/// ein Schnipsel aus Stille wäre keiner.
fn silbenanfang(silben: &[Silbe], von: f64, laenge: f64, takt: f64) -> f64 {
    let vorlauf = laenge * 0.12;
    let anfang = |s: &Silbe| f64::from(s.einsatz) - vorlauf;
    let laeuft = silben
        .iter()
        .rev()
        .find(|s| f64::from(s.einsatz) <= von + laenge);
    if let Some(s) = laeuft
        && von - f64::from(s.einsatz) < takt
    {
        return anfang(s);
    }
    silben
        .iter()
        .find(|s| f64::from(s.einsatz) > von)
        .filter(|s| f64::from(s.einsatz) - von < takt * 0.5)
        .map_or(von, anfang)
}

/// Vorbeiflug: Die Stimme fliegt auf einer Geraden hin und zurück. Laufzeit, Lautstärke, Ort und Luftdämpfung kommen aus
/// demselben Abstand, darum passt die Tonhöhe zur Bewegung.
pub fn doppler(l: &mut [f32], r: &mut [f32], fs: f32, wahl: &Stimmwahl) {
    const SCHALL: f64 = 343.0;
    let (ql, qr) = (l.to_vec(), r.to_vec());
    let periode = wahl.takt_s() * f64::from(wahl.doppler_takte);
    // Höchste Geschwindigkeit bis 48 m/s: gut zwei Halbtöne; der Weg folgt aus der Umlaufzeit.
    let tempo = 48.0 * f64::from(wahl.doppler);
    let weg = (tempo * periode / std::f64::consts::TAU).min(28.0);
    let hoehe = 1.6f64;
    let staerke = wahl.doppler;
    let (mut tl, mut tr) = (0.0f32, 0.0f32);
    for i in 0..l.len() {
        let takte = wahl.takt_bei(i as f32 / fs) / f64::from(wahl.doppler_takte);
        let x = weg * (std::f64::consts::TAU * takte).cos();
        let abstand = (x * x + hoehe * hoehe).sqrt();
        // Nur der Unterschied zählt: Beim Vorbeiflug sitzt die Stimme genau auf dem Schlag.
        let ort = i as f64 - (abstand - hoehe) / SCHALL * f64::from(fs);
        let g = ((hoehe + 5.0) / (abstand + 5.0)) as f32;
        let (ml, mr) = (lies(&ql, ort) * g, lies(&qr, ort) * g);
        let seite = (x / abstand) as f32 * (0.55 + 0.35 * staerke);
        let winkel = (seite + 1.0) * 0.25 * std::f32::consts::PI;
        let mono = 0.5 * (ml + mr);
        // Breite Stimmen behalten ihr Seitensignal, die Mitte wandert.
        let s = 0.5 * (ml - mr);
        let (nl, nr) = (
            mono * winkel.cos() * std::f32::consts::SQRT_2 + s,
            mono * winkel.sin() * std::f32::consts::SQRT_2 - s,
        );
        let grenze = (17_000.0 * (-0.045 * (abstand - hoehe)).exp()).max(2_500.0) as f32;
        let a = 1.0 - (-std::f32::consts::TAU * grenze / fs).exp();
        tl += a * (nl - tl);
        tr += a * (nr - tr);
        l[i] = tl;
        r[i] = tr;
    }
}

/// Zustandsfilter zweiter Ordnung (trapezförmig integriert): Tief, Band und Hoch aus einem Schritt.
#[derive(Clone, Copy)]
struct Filter {
    g: f32,
    k: f32,
    a: f32,
    z: [f32; 2],
}

impl Filter {
    fn neu(hz: f32, guete: f32, fs: f32) -> Self {
        let g = (std::f32::consts::PI * (hz / fs).min(0.47)).tan();
        let k = 1.0 / guete;
        Self {
            g,
            k,
            a: 1.0 / (1.0 + g * (g + k)),
            z: [0.0; 2],
        }
    }

    /// (tief, band, hoch)
    fn schritt(&mut self, x: f32) -> (f32, f32, f32) {
        let v3 = x - self.z[1];
        let v1 = self.a * (self.z[0] + self.g * v3);
        let v2 = self.z[1] + self.g * v1;
        self.z = [2.0 * v1 - self.z[0], 2.0 * v2 - self.z[1]];
        (v2, v1, x - self.k * v1 - v2)
    }
}

/// Die Stimme durch ein Gerät: Telefon (schmales Band), Trichter (Spitze bei 1,8 kHz, hart, kurzer Rückwurf), Funk
/// (gepresst, mit Rauschen, das mit der Stimme auf- und zugeht). Alle drei sind einkanalig.
pub fn farbe(l: &mut [f32], r: &mut [f32], fs: f32, art: Farbe) {
    // Hochpass, Tiefpass, Härte, Spitze, Rauschen
    let (hp, tp, haerte, spitze, rauschen) = match art {
        Farbe::Klar => return,
        Farbe::Telefon => (320.0, 3_400.0, 1.6, 0.0, 0.0),
        Farbe::Trichter => (480.0, 4_200.0, 4.0, 1.4, 0.0),
        Farbe::Funk => (380.0, 2_700.0, 5.0, 0.6, 0.11),
    };
    let zwei = |hz: f32| [Filter::neu(hz, 0.54, fs), Filter::neu(hz, 1.31, fs)];
    let (mut hoch, mut tief) = (zwei(hp), zwei(tp));
    let mut buckel = Filter::neu(1_800.0, 1.1, fs);
    let mut ende = zwei(tp * 1.15);
    let mut hoch2 = Filter::neu(hp * 0.8, 0.707, fs);
    let (auf, ab) = (
        1.0 - (-1.0 / (0.004 * fs)).exp(),
        1.0 - (-1.0 / (0.22 * fs)).exp(),
    );
    let mut huelle = 1e-4f32;
    let mut saat = 0x9E37_79B9u32;
    let versatz = (0.09 * fs) as usize;
    let mut ring = vec![0.0f32; versatz.max(1)];
    let mut p = 0usize;
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        let mut x = 0.5 * (*a + *b);
        for f in &mut hoch {
            x = f.schritt(x).2;
        }
        for f in &mut tief {
            x = f.schritt(x).0;
        }
        x += spitze * buckel.schritt(x).1;
        let h = x.abs();
        huelle += (if h > huelle { auf } else { ab }) * (h - huelle);
        // Gepresst gegen die eigene Hüllkurve: Die Härte hängt nicht an der Aussteuerung der Aufnahme.
        let bezug = huelle.max(1e-4) * 1.4;
        let mut y = (haerte * x / bezug).tanh() * bezug * (0.62 + 0.25 / haerte);
        if rauschen > 0.0 {
            saat ^= saat << 13;
            saat ^= saat >> 17;
            saat ^= saat << 5;
            y += (saat as f32 / u32::MAX as f32 - 0.5) * 2.0 * rauschen * huelle;
        }
        for f in &mut ende {
            y = f.schritt(y).0;
        }
        y = hoch2.schritt(y).2;
        if art == Farbe::Trichter {
            let echo = ring[p];
            ring[p] = y;
            p = (p + 1) % ring.len();
            y += 0.2 * echo;
        }
        *a = y * 1.25;
        *b = *a;
    }
}

/// Sog: Der Hall eines Einsatzes, rückwärts vor ihn gelegt. Er schwillt über `sog_takte` an und endet genau auf der Silbe.
/// Gezogen wird nur in neue Einsätze hinein (davor mindestens eine Sechzehntel Luft), sonst verschmierte jede Zeile.
pub fn sog(l: &mut [f32], r: &mut [f32], fs: f32, wahl: &Stimmwahl, silben: &[Silbe]) {
    let takt = wahl.takt_s() * f64::from(fs);
    let zug = (wahl.sog_s() * f64::from(fs)) as usize;
    let luft = ((takt / 16.0) as i32).max((0.14 * fs) as i32);
    let (ql, qr) = (l.to_vec(), r.to_vec());
    let mut hall = Clubhall::neu(fs);
    for (kennung, wert) in [
        (
            "hall.decaySeconds",
            (wahl.sog_s() * 1.6).clamp(0.5, 12.0) as f32,
        ),
        ("hall.predelayMs", 0.0),
        ("hall.size", 1.0),
        ("hall.lowCutHz", 220.0),
        ("hall.highMult", 0.7),
    ] {
        hall.setze(kennung, wert);
    }
    let mut frei_ab = 0i32;
    for s in silben {
        let neu = s.von - frei_ab >= luft;
        frei_ab = s.bis;
        let von = s.von.max(0) as usize;
        if !neu || von >= ql.len() {
            continue;
        }
        let bis = (s.bis.max(0) as usize)
            .min(von + (takt * 0.5) as usize)
            .min(ql.len());
        let n = bis.saturating_sub(von);
        if n < 64 {
            continue;
        }
        hall.leeren();
        let mut nass = Vec::with_capacity(zug);
        for i in 0..n + zug {
            let (a, b) = if i < n {
                // Die Silbe rückwärts, an ihrem späten Ende weich herein.
                let h = (i as f32 / (0.01 * fs)).min(1.0);
                (ql[bis - 1 - i] * h, qr[bis - 1 - i] * h)
            } else {
                (0.0, 0.0)
            };
            let y = hall.schritt(a, b);
            if i >= n {
                nass.push(y);
            }
        }
        // Laut wie die Silbe an der Stelle, an der er in sie mündet.
        let kraft = |x: &mut dyn Iterator<Item = (f32, f32)>| {
            let (mut summe, mut anzahl) = (0.0f32, 1.0f32);
            for (a, b) in x {
                summe += a * a + b * b;
                anzahl += 1.0;
            }
            (summe / anzahl).sqrt()
        };
        let silbe = kraft(&mut (von..bis).map(|i| (ql[i], qr[i])));
        let muendung = kraft(&mut nass.iter().take(zug / 8).copied());
        let g = wahl.sog * (silbe / muendung.max(1e-6)).min(40.0);
        for (i, (a, b)) in nass.iter().enumerate() {
            let Some(ort) = von.checked_sub(i + 1) else {
                break;
            };
            let fern = 1.0 - i as f32 / zug as f32;
            let nah = ((i as f32 + 1.0) / (0.004 * fs)).min(1.0);
            let h = g * fern * fern.sqrt() * nah;
            l[ort] += a * h;
            r[ort] += b * h;
        }
    }
}

/// Hält die Spitzen unter `decke`, ohne den Rest leiser zu machen: Die Absenkung beginnt 3 ms vor der Spitze und löst sich
/// in rund 80 ms.
pub fn spitzenschutz(stereo: &mut [f32], fs: f32, decke: f32) {
    if stereo.iter().all(|x| x.abs() <= decke) {
        return;
    }
    let mut g: Vec<f32> = stereo
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| decke / f[0].abs().max(f[1].abs()).max(decke))
        .collect();
    let (loesen, greifen) = (
        1.0 - (-1.0 / (0.08 * fs)).exp(),
        1.0 - (-1.0 / (0.001 * fs)).exp(),
    );
    let mut z = 1.0f32;
    for x in g.iter_mut() {
        z = (z + (1.0 - z) * loesen).min(*x);
        *x = z;
    }
    let mut z = 1.0f32;
    for x in g.iter_mut().rev() {
        z = (z + (1.0 - z) * greifen).min(*x);
        *x = z;
    }
    for (f, g) in stereo.as_chunks_mut::<2>().0.iter_mut().zip(&g) {
        f[0] *= g;
        f[1] *= g;
    }
}
