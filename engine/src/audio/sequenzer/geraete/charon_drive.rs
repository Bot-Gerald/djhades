//! Der Drive von Charon: eine Kennlinie hinter Leiter und Verstärker, vierfach überabgetastet, danach Gleichanteil,
//! Ton und Pegelausgleich.
//!
//! Signalfluss je Frame: `x` (Charon nach `gain`) → 4× hoch (Polyphasen-FIR, 65 Taps
//! bei 4·Fs) → Kennlinie bei 4·Fs (weich `tanh(d·x)`, hart `clip(d·x, −1, 1)`,
//! asymmetrisch `tanh(d·x + 0,3) − tanh(0,3)`, `d = 10^(driveDb/20)`) → 4× runter
//! (dasselbe FIR, Phase null) → Hochpass 10 Hz gegen den Gleichanteil → Ton (zwei
//! Tiefpässe erster Ordnung, TPT) → Pegelausgleich aus der Tafel [`ausgleich`]. Die
//! Latenz ist fest: [`LATENZ_FRAMES`] = 16 Frames bei jeder Abtastrate.
//!
//! Steht `acid.driveDb` auf 0 und ist der Weg ausgeblendet, rechnet Charon nichts davon und gibt seinen Wert
//! unverändert aus (Test `drive_null_ist_bitgleich_zum_weg_ohne_drive`). Ein- und Ausschalten blendet über 5 ms
//! zwischen dem direkten Wert und dem Drive-Weg; dabei entsteht für 2 bis 3 ms ein Kammfilter mit der ersten Kerbe
//! bei Fs/32.

use super::vierer::V4;
use crate::audio::dsp::einpol_koeffizient;

/// Taps des FIR bei 4·Fs: `firwin(65, 20 000, kaiser(7,0), fs = 192 000)` (SciPy 1.15.2,
/// in `f32`). Durchlass bis 0,25·Fs (12 kHz bei 48 kHz) ±0,002 dB, Sperrbereich ab
/// 0,583·Fs (28 kHz) unter −74 dB, ab 0,9375·Fs unter −90 dB. Die beiden Werte bei 8 und
/// 56 sind Nullstellen des Sinc und stehen exakt auf null.
const H: [f32; 65] = [
    5.1100236e-5,
    1.152279e-4,
    1.3943834e-4,
    4.013334e-5,
    -2.2664733e-4,
    -5.927751e-4,
    -8.501461e-4,
    -7.1671826e-4,
    0.0,
    1.2089501e-3,
    2.4328704e-3,
    2.913165e-3,
    1.9515359e-3,
    -6.243928e-4,
    -4.109938e-3,
    -6.9491877e-3,
    -7.2726775e-3,
    -3.8293852e-3,
    3.0724637e-3,
    1.1135344e-2,
    1.6559308e-2,
    1.5486653e-2,
    5.960386e-3,
    -1.0425704e-2,
    -2.8060894e-2,
    -3.8546152e-2,
    -3.3446766e-2,
    -7.67487e-3,
    3.782101e-2,
    9.5277086e-2,
    1.51809e-1,
    1.9317774e-1,
    2.0834965e-1,
    1.9317774e-1,
    1.51809e-1,
    9.5277086e-2,
    3.782101e-2,
    -7.67487e-3,
    -3.3446766e-2,
    -3.8546152e-2,
    -2.8060894e-2,
    -1.0425704e-2,
    5.960386e-3,
    1.5486653e-2,
    1.6559308e-2,
    1.1135344e-2,
    3.0724637e-3,
    -3.8293852e-3,
    -7.2726775e-3,
    -6.9491877e-3,
    -4.109938e-3,
    -6.243928e-4,
    1.9515359e-3,
    2.913165e-3,
    2.4328704e-3,
    1.2089501e-3,
    0.0,
    -7.1671826e-4,
    -8.501461e-4,
    -5.927751e-4,
    -2.2664733e-4,
    4.013334e-5,
    1.3943834e-4,
    1.152279e-4,
    5.1100236e-5,
];

/// Breite eines Fensters der Hochtastung: 17 Taps je Phase, auf ein Vielfaches von vier
/// aufgefüllt.
pub(super) const AUF_N: usize = 20;
/// Breite des Fensters der Heruntertastung: 65 Taps, auf 68 aufgefüllt.
pub(super) const AB_N: usize = 68;

/// Die vier Polyphasen der Hochtastung.
static AUF_TAPS: [[f32; AUF_N]; 4] = {
    let mut t = [[0.0f32; AUF_N]; 4];
    let mut p = 0;
    while p < 4 {
        let mut j = 0;
        while j < AUF_N {
            let k = p + 4 * j;
            if k < H.len() {
                t[p][j] = 4.0 * H[k];
            }
            j += 1;
        }
        p += 1;
    }
    t
};

/// Die Heruntertastung: `h[k]`, auf [`AB_N`] aufgefüllt.
static AB_TAPS: [f32; AB_N] = {
    let mut t = [0.0f32; AB_N];
    let mut k = 0;
    while k < H.len() {
        t[k] = H[k];
        k += 1;
    }
    t
};

/// Die feste Latenz des Wegs: je 32 Hochratenframes Gruppenlaufzeit für das Hoch- und das
/// Herunterfiltern, zusammen 64 Hochratenframes = 16 Basisframes.
pub(super) const LATENZ_FRAMES: usize = 16;
// Die Latenz folgt aus der Länge: (65 − 1)/2 Hochratenframes je Filter, zwei Filter, durch 4.
const _: () = assert!(LATENZ_FRAMES * 4 == H.len() - 1);

// Aufteilung des Leitungsplatzes (Indizes in `f32`).
const AUF: usize = 0;
const AB: usize = AUF + 2 * AUF_N;
const DB: usize = AB + 2 * AB_N;
const TON: usize = DB + 1;
const DB_BER: usize = DB + 2;
const TON_BER: usize = DB + 3;
const ART_BER: usize = DB + 4;
const D: usize = DB + 5;
const AUS: usize = DB + 6;
const TON_G: usize = DB + 7;
const DC_R: usize = DB + 8;
const DC_X1: usize = DB + 9;
const DC_Y1: usize = DB + 10;
const TON_S1: usize = DB + 11;
const TON_S2: usize = DB + 12;
/// Anteil der alten Kennlinie während eines Kennlinienwechsels, 1 bis 0 in 5 ms.
const MIX: usize = DB + 13;
/// Ziel des Pegelausgleichs; `AUS` folgt ihm mit dem 5-ms-Glätter.
const AUS_ZIEL: usize = DB + 14;
pub(super) const WEICHE: usize = DB + 15;
/// So viel der Leitung belegt der Drive.
pub(super) const PLATZ: usize = 192;
const _: () = assert!(TON_S2 < MIX && AUS_ZIEL < WEICHE && WEICHE < PLATZ);

/// Ober- und Untergrenze des Reglers (Tafel `acid.driveDb`).
pub(super) const DB_MAX: f32 = 36.0;
/// Vorgabe des Tons (Tafel `acid.driveTon`).
pub(super) const TON_VORGABE_HZ: f32 = 6_000.0;
/// Bias der asymmetrischen Kennlinie: die Obergrenze (−0,3 … +0,3).
pub(super) const BIAS: f32 = 0.3;
/// Ein- und Ausblenden des Wegs.
const UEBERBLEND_S: f32 = 0.005;
const DC_HZ: f32 = 10.0;
pub(super) const WEICHE_HZ: f64 = 250.0;
/// So viele Frames nach dem Verstummen der Stimme sind beide FIR sicher leer: Die Kette
/// antwortet auf einen Impuls bis Frame 32 (17 Basisframes Hochtastung, 65 Taps bei 4·Fs
/// Heruntertastung).
const NACHLAUF: u8 = 32;
/// Darunter gilt der Nachlauf als still (−120 dB).
const STILL: f32 = 1e-6;
/// `ln(10)/20`: dB in den Exponenten.
const DB_LN: f32 = core::f32::consts::LN_10 / 20.0;
/// Hier erreicht die Näherung [`tanh_r`] die Eins; darüber ist sie ±1.
const TANH_GRENZE: f32 = 4.971_79;
const EINBLEND_DB: f32 = 3.0;

/// `tanh` als Padé-Näherung [7/6] (Kettenbruch nach Lambert), begrenzt auf ±1: grösster
/// Fehler 9,6e-5, monoton, ohne Bibliotheksaufruf und auf jeder Plattform gleich.
#[inline]
pub(super) fn tanh_r(x: f32) -> f32 {
    if x >= TANH_GRENZE {
        return 1.0;
    }
    if x <= -TANH_GRENZE {
        return -1.0;
    }
    let x2 = x * x;
    let p = x * (135_135.0 + x2 * (17_325.0 + x2 * (378.0 + x2)));
    let q = 135_135.0 + x2 * (62_370.0 + x2 * (3_150.0 + x2 * 28.0));
    (p / q).clamp(-1.0, 1.0)
}

/// [`tanh_r`] an vier Stellen zugleich, mit denselben Bits.
#[inline(always)]
fn tanh_r4(x: V4) -> V4 {
    let g = V4::gleich;
    let x2 = x * x;
    let p = x * (g(135_135.0) + x2 * (g(17_325.0) + x2 * (g(378.0) + x2)));
    let q = g(135_135.0) + x2 * (g(62_370.0) + x2 * (g(3_150.0) + x2 * g(28.0)));
    p.durch(q).begrenzt(1.0).eins_ab(x, TANH_GRENZE)
}

/// Die Kennlinie an vier Stellen: 0 weich, 1 hart, 2 asymmetrisch.
#[inline(always)]
fn kennlinie4(art: u8, v: V4) -> V4 {
    match art {
        1 => v.begrenzt(1.0),
        2 => tanh_r4(v + V4::gleich(BIAS)) - V4::gleich(tanh_r(BIAS)),
        _ => tanh_r4(v),
    }
}

/// [`kennlinie4`] an einer Stelle: der Maßstab der Proben.
#[cfg(test)]
pub(super) fn kennlinie(art: u8, v: f32) -> f32 {
    match art {
        1 => v.clamp(-1.0, 1.0),
        2 => tanh_r(v + BIAS) - tanh_r(BIAS),
        _ => tanh_r(v),
    }
}

/// Pegelausgleich je Kennlinie für 0 bis 36 dB in Schritten von 1 dB: ein Sinus mit
/// Spitze 0,5 (Charons eigene Spitze liegt bei −5,4 dBFS) behält hinter der Kennlinie
/// seinen Effektivwert (ohne Gleichanteil). Gerechnet mit [`tanh_r`] in `f64`, geprüft
/// von `ausgleich_ist_nachgerechnet`.
static AUSGLEICH: [[f32; 37]; 3] = [
    [
        1.061045, 0.959344, 0.870177, 0.792292, 0.724561, 0.665969, 0.615587, 0.572558, 0.536085,
        0.505418, 0.479845, 0.458691, 0.441318, 0.427131, 0.415584, 0.406192, 0.398528, 0.392237,
        0.387027, 0.382667, 0.378978, 0.375839, 0.373142, 0.370808, 0.368778, 0.367006, 0.365454,
        0.364092, 0.362893, 0.361837, 0.360904, 0.36008, 0.359351, 0.358706, 0.358134, 0.357627,
        0.357176,
    ],
    [
        1.0, 0.891251, 0.794328, 0.707946, 0.630957, 0.562341, 0.501187, 0.465363, 0.443946,
        0.428622, 0.416919, 0.407637, 0.400088, 0.393837, 0.388593, 0.384147, 0.380347, 0.377078,
        0.374252, 0.371797, 0.369656, 0.367785, 0.366145, 0.364704, 0.363436, 0.362318, 0.361331,
        0.360459, 0.359687, 0.359004, 0.358398, 0.357861, 0.357385, 0.356962, 0.356586, 0.356253,
        0.355956,
    ],
    [
        1.14093, 1.027993, 0.928684, 0.841666, 0.76575, 0.699874, 0.643077, 0.594477, 0.55325,
        0.518608, 0.48979, 0.466055, 0.446684, 0.43099, 0.418336, 0.408146, 0.399918, 0.393233,
        0.387747, 0.383194, 0.379372, 0.376133, 0.373365, 0.370978, 0.368909, 0.367107, 0.365533,
        0.364153, 0.362941, 0.361874, 0.360933, 0.360103, 0.359369, 0.35872, 0.358145, 0.357635,
        0.357183,
    ],
];

/// Der Pegelausgleich einer Kennlinie bei `db`, linear zwischen den Tafelwerten.
#[inline]
pub(super) fn ausgleich(art: u8, db: f32) -> f32 {
    let tafel = match art {
        1 => &AUSGLEICH[1],
        2 => &AUSGLEICH[2],
        _ => &AUSGLEICH[0],
    };
    let pos = db.clamp(0.0, DB_MAX);
    let i = (pos as usize).min(35);
    let t = pos - i as f32;
    let a = tafel.get(i).copied().unwrap_or(1.0);
    let b = tafel.get(i + 1).copied().unwrap_or(a);
    a + (b - a) * t
}

/// Vier Summen nebeneinander: Die Kette ist nicht an eine einzige Addition gebunden, und
/// der Übersetzer darf die vier Spuren in ein Register legen.
#[inline]
fn skalar<const N: usize>(a: &[f32; N], b: &[f32; N]) -> f32 {
    let mut s = [0.0f32; 4];
    for (x, y) in a.as_chunks::<4>().0.iter().zip(b.as_chunks::<4>().0) {
        s[0] += x[0] * y[0];
        s[1] += x[1] * y[1];
        s[2] += x[2] * y[2];
        s[3] += x[3] * y[3];
    }
    (s[0] + s[1]) + (s[2] + s[3])
}

/// Die vier Polyphasen der Hochtastung über demselben Fenster, je Phase die Teilsummen von [`skalar`].
#[inline(always)]
fn hochtasten(fenster: &[f32; AUF_N]) -> V4 {
    let mut s = [V4::gleich(0.0); 4];
    for (j, x) in fenster.as_chunks::<4>().0.iter().enumerate() {
        let x = V4::von(x);
        for (s, taps) in s.iter_mut().zip(&AUF_TAPS) {
            *s = *s + V4::von(&taps.as_chunks::<4>().0[j]) * x;
        }
    }
    let [a, b, c, d] = V4::gewendet(s);
    (a + b) + (c + d)
}

/// Der Kern mit einer festen Kennlinie, ohne Blende und ohne Weiche (für die Prüfvektoren).
#[cfg(test)]
pub(super) fn kern(z: &mut [f32; PLATZ], pos: &mut [u8; 2], x: f32, art: u8, d: f32) -> f32 {
    kern_mit(z, pos, x, Form::fest(art), d, None)
}

/// Die Weiche vor der Kennlinie: Koeffizient `G` des Tiefpasses bei 4·Fs und der
/// Pegelausgleich, der dann nur auf den Teil über der Trennfrequenz wirkt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Weiche {
    pub(super) g: f32,
    pub(super) aus: f32,
}

/// Der überabgetastete Kern für einen Basisframe: `x` in den Verlauf, vier Hochratenwerte durch die Form
/// in den zweiten Verlauf, nach dem ersten (Phase null) das Ergebnis. `pos` sind die Lesepunkte der
/// beiden Ringe; jeder Ring steht doppelt im Speicher, damit jedes Fenster ein Stück am Stück ist. Ein
/// Kennlinienwechsel mischt alte und neue Kennlinie hier bei 4·Fs, also vor dem Heruntertasten.
#[inline]
pub(super) fn kern_mit(
    z: &mut [f32; PLATZ],
    pos: &mut [u8; 2],
    x: f32,
    form: Form,
    d: f32,
    weiche: Option<Weiche>,
) -> f32 {
    let p = (usize::from(pos[0]) + AUF_N - 1) % AUF_N;
    z[AUF + p] = x;
    z[AUF + p + AUF_N] = x;
    pos[0] = p as u8;
    let y = match z.get(AUF + p..).and_then(|r| r.first_chunk::<AUF_N>()) {
        Some(fenster) => hochtasten(fenster),
        None => V4::gleich(0.0),
    };
    let d = V4::gleich(d);
    let w = match weiche {
        None => form.werte(d * y),
        Some(wv) => {
            let mut speicher = z[WEICHE];
            let tief = V4::von(&y.feld().map(|y| {
                let v = (y - speicher) * wv.g;
                let tief = v + speicher;
                speicher = tief + v;
                tief
            }));
            z[WEICHE] = speicher;
            tief + form.werte(d * (y - tief)) * V4::gleich(wv.aus)
        }
    };
    let mut q = usize::from(pos[1]) % AB_N;
    // Das Ergebnis liest ab der Phase null. Die drei Werte danach fallen am Ende dieses Fensters auf Taps, die null sind.
    let phase_null = if q == 0 { AB_N - 1 } else { q - 1 };
    for w in w.feld() {
        q = if q == 0 { AB_N - 1 } else { q - 1 };
        z[AB + q] = w;
        z[AB + q + AB_N] = w;
    }
    pos[1] = q as u8;
    match z
        .get(AB + phase_null..)
        .and_then(|r| r.first_chunk::<AB_N>())
    {
        Some(fenster) => skalar(&AB_TAPS, fenster),
        None => 0.0,
    }
}

/// Wie der Kern einen Hochratenwert formt: Kennlinie, die alte Kennlinie mit ihrem Anteil
/// während eines Wechsels und der Anteil der Kennlinie gegen den linearen Weg.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Form {
    pub(super) art: u8,
    pub(super) alt: u8,
    /// Anteil der alten Kennlinie, 0 heisst keine Blende.
    pub(super) blende: f32,
    /// Anteil der Kennlinie gegen den linearen Weg (unter [`EINBLEND_DB`] kleiner 1).
    pub(super) anteil: f32,
}

impl Form {
    /// Nur die Kennlinie `art`, ohne Blende und voll (für die Prüfvektoren).
    #[cfg(test)]
    pub(super) const fn fest(art: u8) -> Self {
        Self {
            art,
            alt: art,
            blende: 0.0,
            anteil: 1.0,
        }
    }

    /// Die vier Hochratenwerte eines Frames durch die Form. Ohne Blende und voll ist das genau [`kennlinie4`].
    #[inline(always)]
    fn werte(self, v: V4) -> V4 {
        let neu = kennlinie4(self.art, v);
        let geformt = if self.blende > 0.0 {
            neu + (kennlinie4(self.alt, v) - neu) * V4::gleich(self.blende)
        } else {
            neu
        };
        if self.anteil >= 1.0 {
            geformt
        } else {
            v + (geformt - v) * V4::gleich(self.anteil)
        }
    }
}

/// Der Anteil der Kennlinie bei `db` Drive: 0 bei 0 dB, 1 ab [`EINBLEND_DB`].
#[inline]
fn anteil(db: f32) -> f32 {
    (db / EINBLEND_DB).clamp(0.0, 1.0)
}

/// Was vom Drive in Charon selbst steht: Ziele, Überblendung, Lesepunkte und der Koeffizient der Weiche (24 B).
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Drive {
    /// Ziel von `acid.driveDb` in dB, 0 heisst aus.
    db_ziel: f32,
    /// Ziel von `acid.driveTon` als log2 der Frequenz.
    ton_ziel: f32,
    /// Anteil des Drive-Wegs am Ausgang, 0 bis 1.
    k: f32,
    /// Die Kennlinie des Reglers und die, die gerade rechnet (sie wechselt beim Anschlag).
    art_ziel: u8,
    art: u8,
    /// Die Kennlinie vor einem Wechsel; ungleich `art`, solange die Blende läuft.
    art_alt: u8,
    /// Beim nächsten Frame den Leitungsplatz leeren und die Glätter setzen.
    frisch: bool,
    /// Ob im Weg noch etwas klingt (auch nach dem Verstummen der Stimme).
    laeuft: bool,
    rest: u8,
    /// Lesepunkte der beiden Ringe.
    pos: [u8; 2],
    /// Koeffizient der Weiche bei 4·Fs; er hängt nur an der Rate und gilt ab dem ersten Frame des Wegs.
    g_weiche: f32,
}

impl Drive {
    /// Aus, mit den Vorgaben der Tafel.
    pub(super) fn neu() -> Self {
        Self {
            db_ziel: 0.0,
            ton_ziel: TON_VORGABE_HZ.log2(),
            k: 0.0,
            art_ziel: 0,
            art: 0,
            art_alt: 0,
            frisch: false,
            laeuft: false,
            rest: 0,
            pos: [0; 2],
            g_weiche: 0.0,
        }
    }

    /// Übernimmt Drive, Kennlinie und Ton aus dem (begrenzten) Reglerblock. Drive und Ton
    /// wirken sofort (geglättet), die Kennlinie beim nächsten Anschlag.
    #[inline]
    pub(super) fn setze(&mut self, db: f32, art: f32, ton_hz: f32) {
        self.db_ziel = db.clamp(0.0, DB_MAX);
        self.art_ziel = art.round().clamp(0.0, 2.0) as u8;
        self.ton_ziel = ton_hz.max(1.0).log2();
    }

    /// Eine neue Instanz beginnt mit dem Drive ihrer Spur ganz eingeblendet.
    pub(super) fn starte(&mut self) {
        self.art = self.art_ziel;
        self.art_alt = self.art_ziel;
        if self.db_ziel > 0.0 {
            self.k = 1.0;
            self.frisch = true;
        }
    }

    /// Ein Neuanschlag übernimmt die Kennlinie des Reglers.
    #[inline]
    pub(super) fn anschlag(&mut self) {
        if self.art_alt == self.art && self.art_ziel != self.art {
            if self.k == 0.0 {
                self.art_alt = self.art_ziel;
            }
            self.art = self.art_ziel;
        }
    }

    /// Ob der Weg rechnet: eingeschaltet oder noch nicht ganz ausgeblendet.
    #[inline]
    pub(super) fn aktiv(&self) -> bool {
        self.k > 0.0 || self.db_ziel > 0.0
    }

    /// Ob im Weg noch etwas nachklingt.
    #[inline]
    pub(super) fn laeuft(&self) -> bool {
        self.laeuft
    }

    /// Ein Frame des Wegs ohne Weiche.
    #[inline]
    pub(super) fn schritt(
        &mut self,
        x: f32,
        basis_ruht: bool,
        fs: f32,
        c_glatt: f32,
        leitung: &mut [f32],
    ) -> f32 {
        self.schritt_mit(x, basis_ruht, fs, c_glatt, leitung, false)
    }

    /// Ein Frame des Wegs. Ohne genug Leitung bleibt der Weg aus und `x` geht durch.
    #[inline]
    pub(super) fn schritt_mit(
        &mut self,
        x: f32,
        basis_ruht: bool,
        fs: f32,
        c_glatt: f32,
        leitung: &mut [f32],
        weiche: bool,
    ) -> f32 {
        let Some(z) = leitung.first_chunk_mut::<PLATZ>() else {
            self.laeuft = false;
            return x;
        };
        let fs = fs.max(1.0);
        let an = self.db_ziel > 0.0;
        if self.frisch || (self.k == 0.0 && an) {
            z.fill(0.0);
            self.pos = [0; 2];
            self.g_weiche = einpol_koeffizient(WEICHE_HZ, 4.0 * f64::from(fs)) as f32;
            self.rest = 0;
            self.frisch = false;
            self.art = self.art_ziel;
            self.art_alt = self.art_ziel;
            z[DB] = self.db_ziel;
            z[TON] = self.ton_ziel;
            z[DB_BER] = f32::NAN;
            z[TON_BER] = f32::NAN;
            // Beim ersten Rechnen steht der Ausgleich gleich auf seinem Ziel (kein Einschwingen).
            z[AUS] = f32::NAN;
            z[DC_R] = (1.0 - core::f32::consts::TAU * DC_HZ / fs).max(0.0);
        }
        let schritt_k = 1.0 / (UEBERBLEND_S * fs).max(1.0);
        self.k = if an {
            (self.k + schritt_k).min(1.0)
        } else {
            (self.k - schritt_k).max(0.0)
        };
        if self.k == 0.0 {
            self.laeuft = false;
            return x;
        }

        // Glätten wie die übrigen sofort wirkenden Regler; neu rechnen nur bei Bewegung.
        z[DB] += (self.db_ziel - z[DB]) * c_glatt;
        if (self.db_ziel - z[DB]).abs() < 1e-4 {
            z[DB] = self.db_ziel;
        }
        z[TON] += (self.ton_ziel - z[TON]) * c_glatt;
        if (self.ton_ziel - z[TON]).abs() < 1e-5 {
            z[TON] = self.ton_ziel;
        }
        let art_f = f32::from(self.art);
        let a = anteil(z[DB].max(0.0));
        if z[DB] != z[DB_BER] || z[ART_BER] != art_f {
            let db = z[DB].max(0.0);
            z[D] = (db * DB_LN).exp();
            // Unter EINBLEND_DB wächst der Ausgleich aus 1.
            let voll = ausgleich(self.art, db);
            z[AUS_ZIEL] = if a >= 1.0 {
                voll
            } else {
                1.0 + (voll - 1.0) * a
            };
            z[DB_BER] = z[DB];
            z[ART_BER] = art_f;
        }
        // Ein Kennlinienwechsel blendet über 5 ms; `MIX` trägt den Anteil der alten Kennlinie.
        if self.art_alt != self.art && z[MIX] <= 0.0 {
            z[MIX] = 1.0;
        }
        // Der Ausgleich steht auf seinem Ziel, denn `z[DB]` ist schon geglättet (ein zweiter
        // Glätter pumpte bei Drive-Sprüngen um bis zu 4,6 dB). Nur während einer
        // Kennlinienblende mischt er den Ausgleich der alten Kennlinie zum Anteil `MIX` ein,
        // damit er nicht springt.
        z[AUS] = if self.art_alt != self.art && z[MIX] > 0.0 {
            let voll_alt = ausgleich(self.art_alt, z[DB].max(0.0));
            let ziel_alt = if a >= 1.0 {
                voll_alt
            } else {
                1.0 + (voll_alt - 1.0) * a
            };
            z[AUS_ZIEL] + (ziel_alt - z[AUS_ZIEL]) * z[MIX]
        } else {
            z[AUS_ZIEL]
        };
        if z[TON] != z[TON_BER] {
            let hoch = (0.45 * fs).max(20.0);
            let fc = z[TON].exp2().clamp(20.0, hoch);
            let g = (core::f32::consts::PI * fc / fs).tan();
            z[TON_G] = g / (1.0 + g);
            z[TON_BER] = z[TON];
        }

        // Unter 1e-20 gilt der Eingang als null. NaN und ±∞ werden null.
        let rein = if x.is_finite() && x.abs() >= 1e-20 {
            x
        } else {
            0.0
        };
        let d = z[D];
        let form = Form {
            art: self.art,
            alt: self.art_alt,
            blende: z[MIX],
            anteil: a,
        };
        let mit_weiche = weiche.then(|| Weiche {
            g: self.g_weiche,
            aus: z[AUS],
        });
        if !weiche {
            // Ohne Weiche liest niemand ihren Speicher.
            z[WEICHE] = 0.0;
        }
        let roh = kern_mit(z, &mut self.pos, rein, form, d, mit_weiche);
        if self.art_alt != self.art {
            z[MIX] = (z[MIX] - schritt_k).max(0.0);
            if z[MIX] <= 0.0 {
                self.art_alt = self.art;
            }
        }
        let dc = roh - z[DC_X1] + z[DC_R] * z[DC_Y1];
        z[DC_X1] = roh;
        z[DC_Y1] = dc;
        let g = z[TON_G];
        let v1 = (dc - z[TON_S1]) * g;
        let y1 = v1 + z[TON_S1];
        z[TON_S1] = y1 + v1;
        let v2 = (y1 - z[TON_S2]) * g;
        let y2 = v2 + z[TON_S2];
        z[TON_S2] = y2 + v2;
        // Unter 1e-20 (−400 dB) auf null, nicht erst subnormal: Sonst klingt der Gleichanteil nach
        // einem verstummten Ton durch alle Grössen bis unter 1e-38 aus, und einzelne Ausgangswerte
        // werden subnormal, bevor die Säuberung greift.
        for i in [DC_X1, DC_Y1, TON_S1, TON_S2, WEICHE] {
            if z[i].abs() < 1e-20 {
                z[i] = 0.0;
            }
        }
        // Unter EINBLEND_DB wirkt der Ton nur zum Anteil `a`.
        let getont = if a >= 1.0 { y2 } else { dc + (y2 - dc) * a };
        // Mit Weiche steht der Ausgleich schon auf dem geformten Teil (der trockene Bass bleibt, wie er ist).
        let nass = if weiche { getont } else { getont * z[AUS] };

        if basis_ruht {
            self.rest = self.rest.saturating_add(1);
            if self.rest > NACHLAUF
                && nass.abs() < STILL
                && z[DC_Y1].abs() < STILL
                && z[TON_S1].abs() < STILL
                && z[TON_S2].abs() < STILL
            {
                z[DC_X1] = 0.0;
                z[DC_Y1] = 0.0;
                z[TON_S1] = 0.0;
                z[TON_S2] = 0.0;
                z[WEICHE] = 0.0;
                self.laeuft = false;
            }
        } else {
            self.rest = 0;
            self.laeuft = true;
        }
        if self.k >= 1.0 {
            nass
        } else {
            x + (nass - x) * self.k
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Vier Hochratenwerte zugleich geben dieselben Bits wie jeder für sich: alle Kennlinien von weit unter bis weit
    /// über ihrer Decke, auch wo keine Zahl ankommt, und die vier Polyphasen. Kontrolle: Eine andere Kennlinie und
    /// eine andere Phase geben andere Werte.
    #[test]
    fn vier_werte_zugleich_wie_jeder_fuer_sich() {
        let bits = |x: [f32; 4]| x.map(f32::to_bits);
        for art in 0..3u8 {
            let mut anders = 0;
            for n in -4_000..4_000i32 {
                let x = [0.0f32, 0.000_3, 0.000_7, 0.001].map(|d| n as f32 * 0.0025 + d);
                let ist = bits(kennlinie4(art, V4::von(&x)).feld());
                assert_eq!(ist, bits(x.map(|x| kennlinie(art, x))), "Art {art}, {x:?}");
                anders += u32::from(ist != bits(x.map(|x| kennlinie((art + 1) % 3, x))));
            }
            assert!(anders > 3_000, "Kontrolle, Art {art}: {anders}");
            let rand = [f32::NAN, TANH_GRENZE, -TANH_GRENZE, 1e30];
            let ist = kennlinie4(art, V4::von(&rand)).feld();
            assert!(ist[0].is_nan());
            assert_eq!(ist[1..], rand.map(|x| kennlinie(art, x))[1..], "Art {art}");
        }
        let mut z = 1u32;
        for _ in 0..500 {
            let fenster: [f32; AUF_N] = core::array::from_fn(|_| {
                z ^= z << 13;
                z ^= z >> 17;
                z ^= z << 5;
                z as i32 as f32 * (1.0 / 2_147_483_648.0)
            });
            let ist = hochtasten(&fenster).feld();
            for (phase, taps) in AUF_TAPS.iter().enumerate() {
                assert_eq!(ist[phase].to_bits(), skalar(taps, &fenster).to_bits());
                assert_ne!(ist[(phase + 1) % 4], skalar(taps, &fenster), "Kontrolle");
            }
        }
    }
}
