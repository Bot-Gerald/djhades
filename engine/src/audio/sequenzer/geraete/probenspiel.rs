//! Der Probenspieler: Ein Ton aus echten Aufnahmen (Klangbank, `audio/klangbank`), stereo. Er ist die Stimme von
//! Threnos.
//!
//! Alles in Takten zu sechzehn Frames ab dem ersten Frame des Tons, darum unabhängig von der Blockgröße; `loslassen`,
//! `binde` und `setze_werte` greifen am nächsten Takt (höchstens 0,33 ms).
//!
//! Die Lesestelle ist kein Zustand, sondern eine Rechnung: `stelle = anfang + basis · (W − W0 + D(t))`. `W` ist die
//! gelesene Zeit des Tons (nur sie läuft mit Gleiten), `D(t)` die Zeitverschiebung aus Vibrato und Schweben in
//! geschlossener Form.

use super::katalog::{GERAET_PARAM_MAX, GeraeteStimme, tafel};
use super::{Innen, Takt};
use crate::audio::klangbank::{
    self, Auftrag, BankKennung, Kerntafel, Klangbank, SCHRITT_MAX, STILLE, TAKT, Zone,
};

/// Der Laufzeitblock der Spur in der Reihenfolge der Tafel (`katalog.rs`, `TAFEL_BANKPOLY`).
type Werte = [f32; GERAET_PARAM_MAX];

const OEFFNEN: usize = 0;
const FAERBUNG: usize = 1;
const BISS: usize = 2;
const AUSKLANG: usize = 3;
const BEWEGUNG: usize = 4;
const WAERME: usize = 5;
const PEGEL: usize = 6;
const BANK: usize = 7;
const EINSATZ: usize = 8;
const ANSTIEG: usize = 9;
const ABFALL: usize = 10;
const HALTEN: usize = 11;
const STAERKE: usize = 12;
const ANSCHLAG: usize = 13;
const ANSCHLAG_FAERBT: usize = 14;
const ZIELFAERBUNG: usize = 15;
const FAHRZEIT: usize = 16;
const SAENGER: usize = 17;
const GROESSE: usize = 18;
const BREITE: usize = 19;
const BESETZUNG: usize = 20;
const LAGE: usize = 21;
const RESONANZ: usize = 22;
const TIEFSCHNITT: usize = 23;
const FILTERHUELLE: usize = 24;
const VIBRATO: usize = 25;
const VIBRATO_TEMPO: usize = 26;
const GLEITEN: usize = 27;
const LOSLASSEN: usize = 28;
const SCHLAG: usize = 29;
const SILBE: usize = 30;
const SILBENPEGEL: usize = 31;
/// Die Vokalspur: Teilung im Takt, dann vier Vokale.
const VOKALTAKT: usize = 32;
const VOKAL_1: usize = 33;
const LUFT: usize = 37;
const DAEMPFEN: usize = 38;

/// Vokalwechsel je Takt zu den Stufen von „Vokalspur“; 0 heißt aus.
const VOKALE_JE_TAKT: [f32; 6] = [0.0, 16.0, 8.0, 4.0, 2.0, 1.0];
const VOKAL_VOR_S: f32 = 0.012;

/// Die Quellnote von „Schlag“ 1 (`schlaege` in der Bank `schlagwerk`), zugleich der feste Ton der Trommelspuren
/// ([`super::katalog::TROMMEL_TONHOEHE`]): Eine Note daneben verstimmt den gewählten Schlag um ihren Abstand.
const SCHLAG_AB: f32 = 36.0;

// Glätterplätze.
const G_OKT: usize = 0;
const G_K: usize = 1;
const G_HP: usize = 2;
const G_WEG: usize = 3;
const G_BEW: usize = 4;
const G_WARM: usize = 5;
const G_PEGEL: usize = 6;
const G_BREITE: usize = 7;
const G_STAERKE: usize = 8;
const G_LUFT: usize = 9;
const GLAETTER: usize = 10;

/// So viele Leser hat ein Ton höchstens: zwei Lagen × drei Sänger × zwei Artikulationen × zwei Ebenen, dazu die
/// Loslass-Schicht. Im Betrieb klingen vier bis acht.
const LESER: usize = 24;
const SAENGER_JE_LAGE: usize = 3;
const SFELDER: usize = 12;

// Aufteilung des Kopfs der Leitung.
const K_FILTER: usize = 0; // Hochpass 4, Tiefpass 8, Körper 2, Seite 1
const K_IST: usize = 16;
const K_KOEF: usize = 28; // Tiefpass resonant 3, Tiefpass fest 3, Hochpass 3; 10 letzte Oktave, 11 letztes k, 12 letzter HP
const K_STUFE: usize = K_KOEF + 14; // Zieltempo je Lage, wählt die Kernstufe
const K_SAENGER: usize = 44; // 2 · 3 · 12
const K_GEWICHT: usize = 116; // 2 · 25
const K_NIVEAU: usize = 166; // zuletzt ausgegebener Pegelfaktor
const K_PUFFER: usize = 168; // 16 · 2
const K_SILBE: usize = 200; // Stärke (0: keine Silbe), Art; dann vier Filter zu vier Zuständen
const K_MUND: usize = K_SILBE + 6; // bei „M“ statt der Filter 2 bis 4.
/// So viele Werte der Leitung benutzt der Ton; mehr muss beim Stimmenklau nicht kopiert werden.
pub const KOPF: usize = K_LUFT + 18;
const K_LUFT: usize = K_SILBE + 18; // vier Filter zu vier Zuständen, dann die Hülle des Bands links und rechts

// Felder eines Sängers im Kopf.
const S_GRUPPE: usize = 0;
const S_VERSCHIEBUNG: usize = 1; // −1 tiefere Nachbarzone, 0 Hauptzone, +1 höhere
const S_FEIN: usize = 2;
const S_VERSATZ: usize = 3;
const S_ANTEIL: usize = 4;
const S_L: usize = 5;
const S_R: usize = 6;
const S_PHASE: usize = 7; // 7, 8, 9: Schweben langsam, schnell, Vibrato
const S_D: usize = 10; // Zeitverschiebung am Taktanfang

const NATUERLICH: u8 = 0;
const FEST: u8 = 1;
const STICH: u8 = 2;
const BOGEN: u8 = 3;

const RUHE: u8 = 0;
const IM_ANSTIEG: u8 = 1;
const IM_ABFALL: u8 = 2;
const IM_AUSKLANG: u8 = 3;
const IM_REST: u8 = 4;

/// Die Stufen von „Silbe“: gehauchtes „H“, hartes „T“, gesummtes „M“.
const SILBE_H: f32 = 1.0;
const SILBE_T: f32 = 2.0;
const SILBE_M: f32 = 3.0;
/// „M“: so lange bleibt der Mund zu, so lange öffnet er sich ([`Probenspieler::mundzeiten`]).
const SUMMEN_S: f32 = 0.11;
const LIPPEN_S: f32 = 0.07;
const SUMMEN_HZ: f32 = 350.0;
/// Beim Öffnen wandert die Grenze um so viele Oktaven nach oben.
const LIPPEN_OKT: f32 = 4.0;
/// Pegel des Summens gegen den offenen Vokal: −5 dB.
const SUMMEN_PEGEL: f32 = 0.562;
/// „Dämpfen“: in dieser Zeit fällt ein klingender Schlag um 60 dB.
const DAEMPFEN_S: f32 = 0.06;
/// „Luft“ bei 1 hebt das Band von 5 bis 8 kHz um 12 dB: Median über alle 219 Zonen der Chorbank,
/// nachgerechnet. Der Anteil des Rauschens liegt darin rund 12 dB unter den neuen Obertönen.
const LUFT_STARK: f32 = 1.55;
const LUFT_RAUSCHEN: f32 = 0.33;
/// So lange klingt ein Konsonant höchstens, in Sekunden.
const SILBE_S: f32 = 0.16;
/// Das Rauschen eines Konsonanten beim Silbenpegel 0,5 im Maß der 16-Bit-Aufnahmen. Eingestellt am Chorstich
/// (`threnos-stich`, Dreiklang): Mit „H“ wie mit „T“ sind die ersten 50 ms zwischen 3,5 und 8 kHz 6,5 dB stärker.
const SILBE_STARK: f32 = 3_000.0;

const T: f32 = TAKT as f32;
/// Cent → relatives Tempo.
pub(super) const CENT: f32 = 0.000_577_622_7;
/// Jede Zone liegt bei −18 LUFS (der Lader gleicht den Bezug der Bank aus); so kommt ein Akkord aus sechs Tönen bei
/// Pegel 0 dB und Stärke 0,75 auf rund −16 LUFS.
pub(super) const AUSGANG: f32 = 0.76 / 32_768.0;
/// Gewicht, unter dem ein Leser nicht gerechnet wird (−60 dB).
pub(super) const LEISE: f32 = 0.001;
/// Ende einer Hülle: −80 dB unter dem Ton, danach 10 ms Ausblenden der Filter.
pub(super) const HUELLE_ENDE: f32 = 1.0e-4;
pub(super) const REST_TAKTE: u8 = 30;
/// So lange wartet ein gehaltener Ton auf seine Bank, in Sekunden; ein Schlag nur kurz (siehe `Probenspieler::warte`).
pub(super) const GEDULD: f32 = 4.0;
const GEDULD_SCHLAG: f32 = 0.05;
/// So viele Frames liest der breiteste Lesekern höchstens hinter der Stelle (64 Koeffizienten).
const VORGRIFF: f64 = 32.0;
/// Annahme der Überblendungen: Korrelation 0,3 zwischen zwei Aufnahmen desselben Tons.
const KORRELATION_2: f32 = 0.6;

/// Was der Callback zum Lesen braucht, für einen Takt ([`klangbank::bereit`]): Die Bank ist unveränderlich und wird nie
/// gelöscht, kann aber zwischen zwei Takten aus dem Arbeitssatz gehen.
#[derive(Clone, Copy)]
pub(super) struct Quelle {
    pub(super) bank: &'static Klangbank,
    pub(super) kerne: &'static Kerntafel,
}

/// Eine Lage: ein angeschlagener oder gebundener Ton. Beim Binden klingen kurz zwei.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Lage {
    w0: f64,
    ton: f32,
    /// Vorlauf vor dem Einsatz in Sekunden (fester Einsatz).
    vorlauf: f32,
    saat: u32,
    /// Tafelnote der Zone (Ton plus Größe).
    quelle: u8,
    ansatz: u8,
    wechsel: u8,
    /// Welche Klangbank der Ton liest ([`BankKennung`]); fest ab dem Anschlag.
    bank: u8,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Probenspieler {
    /// Gelesene Zeit in Bankframes bei Ton 60.
    zeit: f64,
    /// Zuwachs von `zeit` je Ausgabeframe am Taktanfang.
    tempo: f64,
    los_w0: f64,
    lagen: [Lage; 2],
    ziel: [f32; GLAETTER],
    fs: f32,
    c_glatt: f32,
    // Verstärkerhülle
    amp: f32,
    an_x: f32,
    an_dx: f32,
    c_ab: f32,
    c_aus: f32,
    halten: f32,
    // Filterhülle, Biss; dazu der Tiefpass des letzten Takts in Hz, 0 vor dem ersten
    fh: f32,
    fh_okt: f32,
    tiefpass_hz: f32,
    biss: f32,
    c_biss: f32,
    // Vibrato: Hub als Zeitverschiebung in Frames, Umläufe je Takt
    vib_hub: f32,
    vib_schritt: f32,
    // Gleiten und Lagenblende
    gleit_rest: f32,
    gleit_x: f32,
    gleit_dx: f32,
    blende: f32,
    // Vokalfahrt
    farbe_ziel: f32,
    farbe_ab: f32,
    fahrt_x: f32,
    fahrt_dx: f32,
    // Vokalspur: vier Vokale, Wechsel je Takt (0 aus), Lage im Lauf in Takten und ihr Zuwachs je Kontrolltakt
    vokale: [f32; 4],
    vokale_je_takt: f32,
    takt_dx: f32,
    takt_lage: f64,
    // Anschlag
    v_staerke: f32,
    v_pegel: f32,
    los_regler: f32,
    los_pegel: f32,
    besetzung: f32,
    saenger: f32,
    alter: u32,
    saat: u32,
    stufe: u8,
    /// Nächster Frame im Taktpuffer; 16 heißt: neuer Takt nötig.
    stelle: u8,
    /// Takte, bis die Filter ausgeschwungen sind; vor dem ersten Takt eines Tons seine Silbe ([`silbe_verpackt`]).
    rest: u8,
    /// Die Silbe ist ein „M“; [`Self::rest`] trägt dann nur ihren Pegel.
    summt: bool,
    /// Regler „Dämpfen“ beim Anschlag; und ob ein späterer Schlag diesen schon gedämpft hat.
    daempft: bool,
    gedaempft: bool,
    auftrag: u8,
    leser: u8,
    /// Die lauteste Aufnahme des ersten Spielers (Zonennummer), für das Live-Bild.
    zone: u16,
    /// Regler Gleiten beim Anschlag über null: Der nächste Ton bindet, solange dieser gehalten ist.
    gleitend: bool,
}

/// splitmix32 wie `bausteine.rs`.
#[inline]
pub(super) fn misch(saat: u32) -> u32 {
    let mut z = saat.wrapping_add(0x9E37_79B9);
    z = (z ^ (z >> 16)).wrapping_mul(0x21F0_AAAD);
    z = (z ^ (z >> 15)).wrapping_mul(0x735A_2D97);
    z ^ (z >> 15)
}

/// Zufallszahl 0 … 1 aus Saat und Platz.
#[inline]
pub(super) fn los(saat: u32, platz: u32) -> f32 {
    (misch(saat ^ platz.wrapping_mul(0x9E37_79B1)) >> 8) as f32 * (1.0 / 16_777_216.0)
}

/// `sin(2π·x)` für jedes endliche x; Fehler unter 4e−6 (ungerades Polynom auf dem Viertelumlauf).
#[inline]
pub(super) fn sinus(x: f32) -> f32 {
    let u = x - (x + 0.5).floor();
    let v = if u > 0.25 {
        0.5 - u
    } else if u < -0.25 {
        -0.5 - u
    } else {
        u
    };
    let q = v * v;
    v * (std::f32::consts::TAU + q * (-41.341_7 + q * (81.605_1 + q * (-76.705_4 + q * 42.0))))
}

/// Eine abklingende Hülle endet auf null, statt subnormal zu werden (das rechnet der Prozessor viel langsamer).
#[inline]
pub(super) fn ohne_rest(x: f32) -> f32 {
    if x.abs() < 1.0e-9 { 0.0 } else { x }
}

#[inline]
pub(super) fn glatt(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// Leistungsgleiche Überblendung für r = 0,3: `(Gewicht unten, Gewicht oben)` an der Stelle `x` in 0 … 1.
#[inline]
pub(super) fn blende(x: f32) -> (f32, f32) {
    let s = sinus(x * 0.25);
    let c = sinus(0.25 - x * 0.25);
    let n = 1.0 / (1.0 + KORRELATION_2 * s * c).sqrt();
    (c * n, s * n)
}

/// Silbe und Silbenpegel in einem Byte, bis der erste Takt die Leitung hat: oben „T“ statt „H“, darunter der Pegel.
/// 0 heißt: keine Silbe.
#[inline]
fn silbe_verpackt(art: f32, pegel: f32) -> u8 {
    if art < 0.5 * SILBE_H {
        return 0;
    }
    let laut = (pegel.clamp(0.0, 1.0) * 127.0 + 0.5) as u8;
    if laut > 0 && art > 0.5 * (SILBE_H + SILBE_T) {
        laut | 0x80
    } else {
        laut
    }
}

/// Die Hülle eines Konsonanten `t` Sekunden nach dem Anschlag. „T“: ein Schlag von 7 ms und etwas Atem dahinter; „H“:
/// ein Hauch, der in 18 ms anschwillt. Beide enden bei [`SILBE_S`] auf null.
#[inline]
fn silbenhuelle(ist_t: bool, t: f32) -> f32 {
    let ende = ((SILBE_S - t) * 50.0).clamp(0.0, 1.0);
    if ist_t {
        ende * ((t / 0.0008).min(1.0) * (-t / 0.007).exp()
            + 0.22 * (t / 0.004).min(1.0) * (-t / 0.022).exp())
    } else {
        let an = (t / 0.018).min(1.0);
        ende * an * an * (-(t - 0.018).max(0.0) / 0.022).exp()
    }
}

/// Koeffizienten des TPT-Zustandsfilters (Trapezregel) aus `g = tan(π·f/fs)` und Dämpfung `k`.
#[inline]
pub(super) fn svf_koeff(g: f32, k: f32) -> [f32; 3] {
    let a1 = 1.0 / (1.0 + g * (g + k));
    [a1, g * a1, g * g * a1]
}

/// Ein Schritt des Filters auf beiden Seiten: gibt Bandpass und Tiefpass. `z` hält erst beide ersten, dann beide zweiten
/// Zustände (L R L R).
#[inline(always)]
fn svf(z: &mut [f32; 4], x: [f32; 2], a: [f32; 3]) -> ([f32; 2], [f32; 2]) {
    let (mut v1, mut v2) = ([0.0f32; 2], [0.0f32; 2]);
    for i in 0..2 {
        let v3 = x[i] - z[i + 2];
        v1[i] = a[0] * z[i] + a[1] * v3;
        v2[i] = z[i + 2] + a[1] * z[i] + a[2] * v3;
        z[i] = 2.0 * v1[i] - z[i];
        z[i + 2] = 2.0 * v2[i] - z[i + 2];
    }
    (v1, v2)
}

/// Feste Werte der Klangkette in einem Takt: Körper, Hochpass, Tiefpass, Breite, Pegel.
pub(super) struct Kette {
    pub(super) c_warm: f32,
    pub(super) warm: f32,
    pub(super) norm: f32,
    pub(super) c_seite: f32,
    pub(super) breite: f32,
    pub(super) pegel: f32,
    pub(super) dpegel: f32,
}

impl Kette {
    /// `FAHRT`: Die Koeffizienten wandern im Takt gerade zum Ziel. `z`: Hochpass 4, Tiefpass 8, Körper 2, Seite 1.
    #[inline(always)]
    pub(super) fn rechne<const FAHRT: bool>(
        &self,
        ein: &[[f32; 2]; TAKT],
        aus: &mut [[f32; 2]; TAKT],
        z: &mut [f32; 16],
        mut a: [f32; 9],
        d: [f32; 9],
    ) {
        let mut h = [z[0], z[1], z[2], z[3]];
        let mut t = [z[4], z[5], z[6], z[7]];
        let mut u = [z[8], z[9], z[10], z[11]];
        let (mut w, mut seite, mut pegel) = ([z[12], z[13]], z[14], self.pegel);
        for (x, aus) in ein.iter().zip(aus.iter_mut()) {
            if FAHRT {
                for i in 0..9 {
                    a[i] += d[i];
                }
            }
            let mut y = [0.0f32; 2];
            for i in 0..2 {
                w[i] += self.c_warm * (x[i] - w[i]);
                y[i] = (x[i] + self.warm * w[i]) * self.norm;
            }
            let (b, l) = svf(&mut h, y, [a[6], a[7], a[8]]);
            for i in 0..2 {
                y[i] -= std::f32::consts::SQRT_2 * b[i] + l[i];
            }
            let (_, y) = svf(&mut t, y, [a[0], a[1], a[2]]);
            let (_, y) = svf(&mut u, y, [a[3], a[4], a[5]]);
            pegel += self.dpegel;
            let (m, s) = (0.5 * (y[0] + y[1]), 0.5 * (y[0] - y[1]));
            seite += self.c_seite * (s - seite);
            let s = self.breite * (s - seite);
            *aus = [pegel * (m + s), pegel * (m - s)];
        }
        *z = [
            h[0], h[1], h[2], h[3], t[0], t[1], t[2], t[3], u[0], u[1], u[2], u[3], w[0], w[1],
            seite, 0.0,
        ];
    }
}

/// Welche zwei Gruppen einer Bank die Tonhöhe `ton` spielen, die stärkere zuerst, je mit ihrem Gewicht (leistungsgleich
/// überblendet). `besetzung` schiebt die Übergabe: unter null mehr von der tieferen, darüber mehr von der höheren.
#[inline]
pub(super) fn gruppen_bei(bank: &Klangbank, ton: f32, besetzung: f32) -> [(usize, f32); 2] {
    let mut stark = [(0usize, 1.0f32), (0usize, 0.0f32)];
    let mut rest = 1.0f32;
    for g in 0..bank.gruppen.min(bank.uebergabe.len()) {
        let (mitte, breite) = bank.uebergabe[g];
        let x = if g + 1 < bank.gruppen {
            glatt((ton - (mitte - 45.0 * besetzung) + breite) / (2.0 * breite))
        } else {
            0.0
        };
        let (hier, weiter) = blende(x);
        let gewicht = rest * hier;
        rest *= weiter;
        if g == 0 {
            stark[0] = (0, gewicht);
        } else if gewicht > stark[0].1 {
            stark = [(g, gewicht), stark[0]];
        } else if gewicht > stark[1].1 {
            stark[1] = (g, gewicht);
        }
    }
    stark
}

/// Einen Takt einer Aufnahme lesen und auf `aus` addieren. `anfang` ist die Stelle bei `x = 0`, `schritt_ein` zählt
/// Bankframes je gelesenem Frame, `x` ist die gelesene Zeit am Taktanfang und am Taktende, `tempo_ziel` wählt die
/// Kernstufe, `g` sind die Gewichte links und rechts am Anfang und am Ende. Hinter der Schleife geht es an ihren
/// Anfang; ohne Schleife blendet der Leser vor dem Ende aus.
#[allow(clippy::too_many_arguments)]
#[inline]
pub(super) fn lies_zone(
    q: Quelle,
    zone: &Zone,
    anfang: f64,
    schritt_ein: f64,
    x: [f64; 2],
    tempo_ziel: f64,
    mut g: [[f32; 2]; 2],
    aus: &mut [[f32; 2]; TAKT],
) -> bool {
    let (start, a, b) = (
        f64::from(zone.start),
        f64::from(zone.schleife_a),
        f64::from(zone.schleife_b),
    );
    let mut von = anfang + schritt_ein * x[0];
    let schritt = (schritt_ein * (x[1] - x[0]) * (1.0 / TAKT as f64)).clamp(0.0, SCHRITT_MAX);
    let mut lebt = true;
    if b > 0.0 {
        if von >= b {
            let l = b - a;
            let u = von - a;
            von = a + (u - (u / l).floor() * l).clamp(0.0, l - 1.0e-6);
        }
    } else {
        let ende = f64::from(zone.ende);
        if von >= ende {
            return false;
        }
        // Hinter `ende` stehen nur `STILLE` Frames, dann kommt die nächste Aufnahme. Läse der nächste Takt darüber
        // hinaus (nur bei hoch gespielten Tönen), blendet der Leser schon in diesem auf null.
        if von + 2.0 * TAKT as f64 * schritt + VORGRIFF > ende + f64::from(STILLE) {
            g[1] = [0.0, 0.0];
            lebt = false;
        }
    }
    if von < start {
        return true; // der spätere Sänger wartet noch
    }
    const FEST32: f64 = 4_294_967_296.0;
    let auftrag = Auftrag {
        stelle: (u64::from(zone.start) << 32) + ((von - start) * FEST32) as u64,
        schritt: (schritt * FEST32) as u64,
        stufe: Kerntafel::stufe(schritt_ein * tempo_ziel),
        g: g[0],
        dg: [
            (g[1][0] - g[0][0]) * (1.0 / T),
            (g[1][1] - g[0][1]) * (1.0 / T),
        ],
    };
    q.kerne.lies_takt(q.bank.pcm(), &auftrag, aus);
    lebt
}

/// Ein Reglerwert, auf den Bereich der Tafel geklemmt; Nicht-Endliches wird zur Vorgabe.
#[inline]
fn w(werte: &Werte, i: usize) -> f32 {
    let Some((x, d)) = werte.get(i).zip(tafel(GeraeteStimme::BankPoly).get(i)) else {
        return 0.0;
    };
    if x.is_finite() {
        x.clamp(d.min as f32, d.max as f32)
    } else {
        d.vorgabe as f32
    }
}

impl Probenspieler {
    /// Ein stiller Platz bei der Geräterate `fs`; die Saat ist die Identität des Schlags.
    pub fn neu(fs: f32, saat: u32) -> Self {
        let fs = if fs.is_finite() {
            fs.clamp(8_000.0, 384_000.0)
        } else {
            48_000.0
        };
        let still = Lage {
            w0: 0.0,
            ton: 60.0,
            vorlauf: 0.0,
            saat,
            quelle: 60,
            ansatz: FEST,
            wechsel: 0,
            bank: 0,
        };
        Self {
            zeit: 0.0,
            tempo: 0.0,
            los_w0: 0.0,
            lagen: [still; 2],
            ziel: [0.0; GLAETTER],
            fs,
            c_glatt: 1.0 - (-T / (0.006 * fs)).exp(),
            amp: 0.0,
            an_x: 0.0,
            an_dx: 1.0,
            c_ab: 1.0,
            c_aus: 0.9,
            halten: 1.0,
            fh: 0.0,
            fh_okt: 0.0,
            tiefpass_hz: 0.0,
            biss: 0.0,
            c_biss: (-T / (0.07 * fs)).exp(),
            vib_hub: 0.0,
            vib_schritt: 0.0,
            gleit_rest: 0.0,
            gleit_x: 1.0,
            gleit_dx: 1.0,
            blende: 1.0,
            farbe_ziel: 0.0,
            farbe_ab: 0.0,
            fahrt_x: 0.0,
            fahrt_dx: 0.0,
            vokale: [0.5; 4],
            vokale_je_takt: 0.0,
            takt_dx: 0.0,
            takt_lage: 0.0,
            v_staerke: 0.0,
            v_pegel: 1.0,

            los_regler: 0.0,
            los_pegel: 0.0,
            besetzung: 0.0,
            saenger: 0.0,
            alter: 0,
            saat,
            stufe: RUHE,
            stelle: TAKT as u8,
            rest: 0,
            summt: false,
            daempft: false,
            gedaempft: false,
            auftrag: 0,
            leser: 6,
            zone: u16::MAX,
            gleitend: false,
        }
    }

    /// Regler, die im klingenden Ton wirken, als Ziele der Glätter; Zeiten ab dem nächsten Takt.
    /// Echtzeit-fest, aber nicht je Frame: rund acht Potenzen und Logarithmen je Reglerwechsel.
    pub fn setze_werte(&mut self, werte: &Werte) {
        let je_takt = |sekunden: f32| 10f32.powf(-3.0 * T / (sekunden * self.fs).max(T));
        self.c_ab = je_takt(w(werte, ABFALL));
        if !self.gedaempft {
            self.c_aus = je_takt(w(werte, AUSKLANG));
        }
        self.halten = w(werte, HALTEN);
        self.ziel[G_OKT] = w(werte, OEFFNEN).log2();
        self.ziel[G_K] = 0.765_366_9 * 0.18f32.powf(w(werte, RESONANZ));
        self.ziel[G_HP] = w(werte, TIEFSCHNITT).log2();
        self.ziel[G_WEG] = w(werte, FAERBUNG);
        self.farbe_ziel = w(werte, ZIELFAERBUNG);
        self.ziel[G_BEW] = w(werte, BEWEGUNG);
        self.ziel[G_WARM] = w(werte, WAERME);
        self.ziel[G_PEGEL] = 10f32.powf(w(werte, PEGEL) / 20.0) * AUSGANG;
        self.ziel[G_BREITE] = w(werte, BREITE);
        self.ziel[G_STAERKE] = w(werte, STAERKE);
        self.ziel[G_LUFT] = w(werte, LUFT);
        self.vokale = std::array::from_fn(|i| w(werte, VOKAL_1 + i));
        self.vokale_je_takt = VOKALE_JE_TAKT
            .get((w(werte, VOKALTAKT) + 0.5) as usize)
            .copied()
            .unwrap_or(0.0);
        let hz = w(werte, VIBRATO_TEMPO);
        self.vib_schritt = hz * T / self.fs;
        self.vib_hub = w(werte, VIBRATO) * CENT * self.fs / (std::f32::consts::TAU * hz);
    }

    /// Ein anderes Tempo: Die Vokalspur läuft von ihrer Stelle im neuen Takt weiter. Ohne Tempo gelten zwei Sekunden je
    /// Takt (120 BPM). Echtzeit-fest: eine Division.
    pub fn tempo(&mut self, takt: Takt) {
        let frames = if takt.frames > 0.0 {
            takt.frames
        } else {
            2.0 * self.fs
        };
        self.takt_dx = T / frames;
    }

    /// Schlägt den Ton an. Jede Note bekommt ihren eigenen Platz (wie Makaria).
    pub fn starte_mit(&mut self, note: u8, anschlag: u8, werte: &Werte, takt: Takt) {
        *self = Self::neu(self.fs, self.saat);
        self.setze_werte(werte);
        self.takt_lage = takt.lage;
        self.tempo(takt);
        let v = f32::from(anschlag.clamp(1, 127)) / 127.0;
        let a = w(werte, ANSCHLAG);
        self.v_staerke = a * (v - 0.787) * 1.5;
        self.v_pegel = (1.0 - 0.5 * a) + 0.5 * a * (v / 0.787).powf(1.4);
        self.farbe_ab =
            w(werte, ANSCHLAG_FAERBT) * (v - 0.787) * if v < 0.787 { 1.27 } else { 4.69 };
        let fahrzeit = w(werte, FAHRZEIT);
        self.fahrt_dx = if fahrzeit > 0.0 {
            T / (fahrzeit * self.fs)
        } else {
            0.0
        };
        self.fh = 1.0;
        self.fh_okt = w(werte, FILTERHUELLE);
        self.biss = w(werte, BISS);
        self.besetzung = w(werte, BESETZUNG);
        self.saenger = w(werte, SAENGER);
        self.los_regler = w(werte, LOSLASSEN);
        self.gleitend = w(werte, GLEITEN) > 0.0;
        self.daempft = w(werte, DAEMPFEN) >= 0.5;
        self.rest = silbe_verpackt(w(werte, SILBE), w(werte, SILBENPEGEL));
        self.summt = w(werte, SILBE) > 0.5 * (SILBE_T + SILBE_M);
        let anstieg = w(werte, ANSTIEG);
        self.an_dx = (T / (anstieg * self.fs)).min(1.0);
        let ansatz = (w(werte, EINSATZ) + 0.5) as u8;
        self.lagen[0] = self.lage(
            note,
            werte,
            ansatz.min(STICH),
            (0.5 * (anstieg - 0.01)).clamp(0.0, 0.12),
            0.0,
        );
        self.tempo = self.tempo_bei(self.lagen[0].ton);
        self.stufe = IM_ANSTIEG;
        self.auftrag = 1;
    }

    /// Bindet einen neuen Ton an den gehaltenen: kein neuer Ansatz, die Tonhöhe gleitet, die Aufnahmen blenden in 60 ms
    /// über. Ein gemeinsamer Ton zweier Akkorde bleibt liegen, wie er ist, auch wenn ihn im selben Takt erst sein
    /// Nachbar genommen hat. Ist der Ton schon losgelassen, wird neu angeschlagen.
    pub fn binde(&mut self, note: u8, anschlag: u8, werte: &Werte, takt: Takt) {
        if !matches!(self.stufe, IM_ANSTIEG | IM_ABFALL) || self.auftrag == 1 {
            return self.starte_mit(note, anschlag, werte, takt);
        }
        let gleich = self.lage(note, werte, BOGEN, 0.0, self.zeit);
        let selbe =
            |l: &Lage| (gleich.ton, gleich.quelle, gleich.bank) == (l.ton, l.quelle, l.bank);
        if selbe(&self.lagen[0]) {
            return;
        }
        let jetzt = self.tonhoehe();
        // Die vorige Bindung hat noch keinen Takt gerechnet: Ihr alter Ton klingt weiter und liegt schon hinten.
        let offen = self.auftrag == 2;
        if offen && selbe(&self.lagen[1]) {
            self.lagen[0] = self.lagen[1];
            self.gleit_rest = jetzt - self.lagen[0].ton;
            self.gleit_x = if self.gleit_rest == 0.0 { 1.0 } else { 0.0 };
            self.blende = 1.0;
            self.auftrag = 0;
            return;
        }
        let alt_behalten = self.blende < 0.5;
        if !alt_behalten {
            self.lagen[1] = self.lagen[0];
        }
        self.saat = misch(self.saat ^ 0xB06E_0001);
        self.lagen[0] = self.lage(note, werte, BOGEN, 0.0, self.zeit);
        self.gleit_rest = jetzt - self.lagen[0].ton;
        self.gleit_x = 0.0;
        self.gleit_dx = T / (w(werte, GLEITEN).max(0.02) * self.fs);
        self.blende = 0.0;
        self.auftrag = if alt_behalten && !offen { 3 } else { 2 };
    }

    fn lage(&self, note: u8, werte: &Werte, ansatz: u8, vorlauf: f32, w0: f64) -> Lage {
        let bank = BankKennung::aus_regler(w(werte, BANK));
        let schlag = w(werte, SCHLAG).round();
        let gespielt = f32::from(note.min(127)) + w(werte, LAGE);
        // Schlagwerk: „Schlag“ wählt die Aufnahme, Note und Lage verstimmen sie nur noch.
        let (ton, quelle) = if bank == BankKennung::Schlagwerk && schlag >= 1.0 {
            let quelle = SCHLAG_AB + schlag - 1.0;
            (quelle + gespielt - SCHLAG_AB, quelle)
        } else {
            (gespielt, gespielt.clamp(0.0, 127.0) + w(werte, GROESSE))
        };
        let ton = ton.clamp(0.0, 127.0);
        let quelle = quelle.round().clamp(0.0, 127.0) as u8;
        let saat = misch(self.saat ^ u32::from(note).wrapping_mul(0x0100_0193));
        Lage {
            w0,
            ton,
            vorlauf,
            saat,
            quelle,
            ansatz,
            wechsel: (saat >> 24) as u8,
            bank: bank as u8,
        }
    }

    /// Gate zu: Die Hülle geht von ihrem Wert aus in den Ausklang.
    pub fn loslassen(&mut self) {
        if matches!(self.stufe, IM_ANSTIEG | IM_ABFALL) {
            self.stufe = IM_AUSKLANG;
            let gehalten = self.alter as f32 * T / self.fs;
            self.los_pegel = self.los_regler * self.amp.max(0.25) * 10f32.powf(-0.25 * gehalten);
            self.los_w0 = self.zeit;
        }
    }

    /// Ob dieser Schlag dämpft, was auf seiner Spur noch klingt.
    #[inline]
    pub fn daempft(&self) -> bool {
        self.daempft
    }

    /// Ein neuer Schlag legt die Hand auf diesen: Er klingt in [`DAEMPFEN_S`] aus, ohne Loslass-Aufnahme. Was im selben
    /// Augenblick angeschlagen ist (noch kein Takt gerechnet), gehört zum neuen Schlag und bleibt. Echtzeit-fest.
    pub fn daempfe(&mut self) {
        if self.auftrag == 1 || !matches!(self.stufe, IM_ANSTIEG | IM_ABFALL | IM_AUSKLANG) {
            return;
        }
        if self.stufe != IM_AUSKLANG {
            self.los_w0 = self.zeit;
        }
        self.stufe = IM_AUSKLANG;
        self.gedaempft = true;
        self.los_pegel = 0.0;
        self.c_aus = 10f32.powf(-3.0 * T / (DAEMPFEN_S * self.fs).max(T));
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        self.stufe == RUHE
    }

    /// Innenwerte. Der Ton ist der des Gleitens ohne Vibrato: Das hat jede Stimme der Gruppe für sich.
    pub fn innen(&self) -> Innen {
        Innen {
            filter_hz: if self.tiefpass_hz > 0.0 {
                self.tiefpass_hz
            } else {
                f32::NAN
            },
            huelle: self.amp,
            filterhuelle: self.fh,
            ton_hz: 440.0 * ((self.tonhoehe() - 69.0) / 12.0).exp2(),
            ..Innen::NICHTS
        }
    }

    /// Wie [`Self::innen`], dazu in `eigen`, was nur echte Aufnahmen haben: wo die Aufnahme des ersten Spielers gerade
    /// gelesen wird (0 ihr Anfang, 1 ihr Ende; in der Schleife gefaltet), welche Stärke klingt (0 die leiseste Aufnahme,
    /// 1 die lauteste) und wie viele Spieler klingen.
    pub fn innen_aus(&self, leitung: &[f32]) -> Innen {
        let grund = self.innen();
        let lage = &self.lagen[0];
        let (Some(k), Some((bank, _))) = (
            leitung.get(..KOPF),
            klangbank::bereit(BankKennung::aus_regler(f32::from(lage.bank))),
        ) else {
            return grund;
        };
        let Some(zone) = bank.zone(self.zone) else {
            return grund;
        };
        let s = &k[K_SAENGER..K_SAENGER + SFELDER];
        let schritt = zone.basis * f64::from(s[S_FEIN]) * (bank.rate / f64::from(self.fs));
        let mut p = Self::anfang(bank.rate, zone, lage, s) + schritt * (self.zeit - lage.w0);
        let (a, b) = (f64::from(zone.schleife_a), f64::from(zone.schleife_b));
        if b > a && p >= b {
            p = a + (p - a) % (b - a);
        }
        let start = f64::from(zone.start);
        let lang = (f64::from(zone.ende.max(zone.schleife_b)) - start).max(1.0);
        let schicht = if bank.ebenen < 2 {
            f32::NAN
        } else if bank.solist {
            k[K_NIVEAU + 1]
        } else {
            (k[K_IST + G_STAERKE] + self.v_staerke + 0.45 * self.biss).clamp(0.0, 1.0)
        };
        let spieler = k[K_GEWICHT..K_GEWICHT + 8 * SAENGER_JE_LAGE]
            .as_chunks::<8>()
            .0
            .iter()
            .filter(|g| g.iter().any(|x| *x != 0.0))
            .count();
        Innen {
            eigen: [
                ((p - start) / lang).clamp(0.0, 1.0) as f32,
                schicht,
                spieler as f32,
            ],
            ..grund
        }
    }

    /// Welche Aufnahme gelesen wird und in welcher Tonhöhe.
    #[cfg(test)]
    pub fn quelle_und_ton(&self) -> (u8, f32) {
        (self.lagen[0].quelle, self.lagen[0].ton)
    }

    /// Was der Ton gerade im Livebudget wiegt: eine Einheit für die Klangkette, dazu je drei gelesene Aufnahmen eine, und eine für
    /// „Luft“. Sechs Leser (gehalten) wiegen drei, eine Vokalfahrt mit zwölf fünf, ein Ausklang zwei.
    #[inline]
    pub fn gewicht(&self) -> u8 {
        (1 + self.leser.div_ceil(3) + u8::from(self.ziel[G_LUFT] > 0.0)).min(9)
    }

    /// Nur für Tests: wie viele Aufnahmen der letzte Takt gelesen hat.
    #[cfg(test)]
    pub fn leser(&self) -> u8 {
        self.leser
    }

    /// Nur für Tests: wohin der Vokal jetzt will, in Artikulationen von `bank`.
    #[cfg(test)]
    pub fn vokalziel(&self, bank: &Klangbank) -> f32 {
        self.weg_ziel(bank)
    }

    /// Ob ein neuer Ton an diesen bindet, solange er gehalten ist.
    #[inline]
    pub fn gleitet(&self) -> bool {
        self.gleitend && matches!(self.stufe, IM_ANSTIEG | IM_ABFALL)
    }

    fn tempo_bei(&self, ton: f32) -> f64 {
        (f64::from(ton - 60.0) * (1.0 / 12.0)).exp2()
    }

    /// Die Tonhöhe jetzt, mit Gleiten, ohne Vibrato.
    fn tonhoehe(&self) -> f32 {
        self.lagen[0].ton + self.gleit_rest * (1.0 - glatt(self.gleit_x))
    }

    /// Ein Frame. Gerechnet wird alle sechzehn Frames, dazwischen nur aus dem Taktpuffer gegeben.
    ///
    /// Die Bank kommt je Takt aus dem Register (zwei atomare Lesungen).
    #[inline]
    pub fn naechstes_stereo(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        let Some(k) = leitung
            .get_mut(..KOPF)
            .and_then(|k| <&mut [f32; KOPF]>::try_from(k).ok())
        else {
            return (0.0, 0.0);
        };
        if usize::from(self.stelle) >= TAKT {
            if self.stufe == RUHE {
                return (0.0, 0.0);
            }
            let Some((bank, kerne)) =
                klangbank::bereit(BankKennung::aus_regler(f32::from(self.lagen[0].bank)))
            else {
                self.warte();
                return (0.0, 0.0);
            };
            if self.auftrag == 1 {
                // hat beim Warten Frames gezählt; die Vokalspur steht trotzdem im Takt
                self.takt_lage += f64::from(self.alter) * f64::from(self.takt_dx / T);
                self.alter = 0;
            }
            self.takt(k, Quelle { bank, kerne });
            self.stelle = 0;
        }
        let i = K_PUFFER + 2 * usize::from(self.stelle & (TAKT as u8 - 1));
        self.stelle += 1;
        (k[i], k[i + 1])
    }

    /// Ein Frame ohne Bank. Losgelassen verfällt der Ton sofort, gehalten nach [`GEDULD`]; ein Schlag schon nach
    /// [`GEDULD_SCHLAG`]. Ein frischer Ton hat noch nichts gelesen, darum zählt `alter` so lange die Frames.
    #[cold]
    pub(super) fn warte(&mut self) {
        if self.auftrag == 1 {
            self.alter = self.alter.saturating_add(1);
        }
        let geduld = if self.lagen[0].bank == BankKennung::Schlagwerk as u8 {
            GEDULD_SCHLAG
        } else {
            GEDULD
        };
        if self.stufe >= IM_AUSKLANG || (self.auftrag == 1 && self.alter as f32 > geduld * self.fs)
        {
            self.stufe = RUHE;
        }
    }

    /// Nichts klingt mehr: alles auf null, der Platz ist exakt still.
    fn verstumme(&mut self, k: &mut [f32; KOPF]) {
        *k = [0.0; KOPF];
        self.stufe = RUHE;
        self.amp = 0.0;
    }

    /// Verteilt die Sänger einer frischen Lage: Gruppen nach Tonhöhe und Besetzung, Nachbarzonen, Versatz, Lage im Bild.
    fn richte_ein(&self, k: &mut [f32; KOPF], bank: &Klangbank) {
        let lage = &self.lagen[0];
        let stark = gruppen_bei(bank, lage.ton, self.besetzung);
        let zweite = stark[1].1 > 0.03;
        let (n2, n3) = (
            0.63 * glatt(2.0 * self.saenger),
            0.5 * glatt(2.0 * self.saenger - 1.0),
        );
        let seite = if los(lage.saat, 1) < 0.5 { -1.0 } else { 1.0 };
        let richtung = if los(lage.saat, 2) < 0.5 { -1.0 } else { 1.0 };
        // (Gruppe, Verschiebung, Gewicht, Lage im Bild)
        let liste: [(usize, f32, f32, f32); 3] = if zweite {
            [
                (stark[0].0, 0.0, stark[0].1, 0.16 * seite),
                (stark[1].0, 0.0, stark[1].1, -0.16 * seite),
                (stark[0].0, richtung, n2 * stark[0].1, -0.4 * seite),
            ]
        } else {
            [
                (stark[0].0, 0.0, 1.0, 0.0),
                (stark[0].0, richtung, n2, 0.42 * seite),
                (stark[0].0, -richtung, n3, -0.5 * seite),
            ]
        };
        let norm = 1.0
            / liste
                .iter()
                .map(|s| s.2 * s.2)
                .sum::<f32>()
                .max(1.0e-6)
                .sqrt();
        for (i, (gruppe, verschiebung, gewicht, bild)) in liste.into_iter().enumerate() {
            let p = 16 * i as u32 + 3;
            let nachbar = verschiebung != 0.0;
            let cent = (los(lage.saat, p) * 2.0 - 1.0) * if nachbar { 4.0 } else { 1.5 };
            let ms = (4.0 + 22.0 * los(lage.saat, p + 1)) * if i == 1 { 1.0 } else { -1.0 };
            let s = K_SAENGER + i * SFELDER;
            k[s + S_GRUPPE] = gruppe as f32;
            k[s + S_VERSCHIEBUNG] = verschiebung;
            k[s + S_FEIN] = 1.0 + cent * CENT;
            k[s + S_VERSATZ] = if nachbar && lage.ansatz < STICH {
                ms * 0.001
            } else {
                0.0
            };
            k[s + S_ANTEIL] = 0.6 * los(lage.saat, p + 2);
            k[s + S_L] = gewicht * norm * (1.0 - bild.max(0.0));
            k[s + S_R] = gewicht * norm * (1.0 + bild.min(0.0));
            for j in 0..3 {
                k[s + S_PHASE + j] = los(lage.saat, p + 3 + j as u32);
            }
            k[s + S_D] = 0.0;
        }
    }

    /// Frischer oder gebundener Ton: Kopf der Leitung einrichten (die Leitung ist erst hier greifbar).
    fn beginne(&mut self, k: &mut [f32; KOPF], bank: &Klangbank) {
        if self.auftrag == 1 {
            *k = [0.0; KOPF];
            let weg = self.weg_ziel(bank);
            k[K_IST..K_IST + GLAETTER].copy_from_slice(&self.ziel);
            k[K_IST + G_WEG] = if bank.fahrbar { weg } else { weg.round() };
            k[K_KOEF + 10] = -1.0; // noch keine Koeffizienten
            let laut = f32::from(self.rest & 0x7F) * (1.0 / 127.0);
            if self.summt {
                (k[K_MUND], k[K_MUND + 1]) = self.mundzeiten();
            }
            (k[K_SILBE], k[K_SILBE + 1]) = if self.summt {
                // Wie geschlossen der Mund ist: schon beim halben Pegel fast ganz.
                (1.0 - (1.0 - laut).powi(4), SILBE_M)
            } else {
                (
                    4.0 * laut * laut * SILBE_STARK * (self.fs * (1.0 / 48_000.0)).sqrt(),
                    if self.rest & 0x80 != 0 {
                        SILBE_T
                    } else {
                        SILBE_H
                    },
                )
            };
            self.rest = 0;
        } else if self.auftrag == 2 {
            k.copy_within(K_SAENGER..K_SAENGER + 3 * SFELDER, K_SAENGER + 3 * SFELDER);
            k.copy_within(K_GEWICHT..K_GEWICHT + LESER, K_GEWICHT + LESER);
        }
        if self.auftrag >= 2 {
            k[K_GEWICHT..K_GEWICHT + LESER].fill(0.0);
        }
        self.richte_ein(k, bank);
        for (i, l) in self.lagen.iter().enumerate() {
            k[K_STUFE + i] = self.tempo_bei(l.ton) as f32;
        }
        self.auftrag = 0;
    }

    /// Wohin der Färbungsweg will: Regler plus Anschlag, dazu die Fahrt im Ton; in Artikulationen gezählt. Mit einer
    /// Vokalspur steht statt Regler und Fahrt der Vokal, der an dieser Stelle des Takts dran ist: für alle Töne
    /// derselbe, weil jeder von der Lage des Laufs aus zählt.
    fn weg_ziel(&self, bank: &Klangbank) -> f32 {
        if self.vokale_je_takt > 0.0 {
            let vor = VOKAL_VOR_S * self.fs * self.takt_dx * (1.0 / T);
            let nr = (self.takt_lage + f64::from(vor)) * f64::from(self.vokale_je_takt);
            let vokal = self.vokale[(nr.max(0.0) as u64 & 3) as usize];
            return (vokal + self.farbe_ab).clamp(0.0, 1.0) * (bank.weg_laenge - 1) as f32;
        }
        let von = self.ziel[G_WEG] + self.farbe_ab;
        let x = von + (self.farbe_ziel - self.ziel[G_WEG]) * glatt(self.fahrt_x);
        x.clamp(0.0, 1.0) * (bank.weg_laenge - 1) as f32
    }

    /// Glätter und Färbungsweg einen Takt weiter: gibt `(vorher, nachher)` des Wegs.
    fn gleite(&mut self, k: &mut [f32; KOPF], bank: &Klangbank) -> (f32, f32) {
        let alt = k[K_IST + G_WEG];
        for i in 0..GLAETTER {
            if i != G_WEG {
                let z = &mut k[K_IST + i];
                let d = self.ziel[i] - *z;
                *z = if d.abs() <= 1.0e-6 * self.ziel[i].abs().max(1.0e-3) {
                    self.ziel[i]
                } else {
                    *z + self.c_glatt * d
                };
            }
        }
        self.takt_lage += f64::from(self.takt_dx);
        if !bank.fahrbar {
            return (alt, alt);
        }
        self.fahrt_x = (self.fahrt_x + self.fahrt_dx).min(1.0);
        let d = self.weg_ziel(bank) - alt;
        let mut neu = alt + (self.c_glatt * d).clamp(-0.06, 0.06);
        if d.abs() < 1.0e-5 {
            neu = alt + d;
        }
        // An einer Artikulation anhalten: Erst wenn der andere Leser genau null trägt, wechselt er die Aufnahme.
        let unten = alt.floor();
        if neu > unten + 1.0 || (alt == unten && neu > unten + 1.0) {
            neu = unten + 1.0;
        } else if alt > unten && neu < unten {
            neu = unten;
        }
        k[K_IST + G_WEG] = neu;
        (alt, neu)
    }

    /// Die Verstärkerhülle einen Takt weiter; der Wert am Taktende.
    fn huelle(&mut self) -> f32 {
        match self.stufe {
            IM_ANSTIEG => {
                self.an_x = (self.an_x + self.an_dx).min(1.0);
                self.amp = glatt(self.an_x);
                if self.an_x >= 1.0 {
                    self.stufe = IM_ABFALL;
                }
            }
            IM_ABFALL => {
                self.amp = self.halten + (self.amp - self.halten) * self.c_ab;
                if self.amp < HUELLE_ENDE {
                    self.amp = 0.0;
                    self.stufe = IM_REST;
                    self.rest = REST_TAKTE;
                }
            }
            IM_AUSKLANG => {
                self.amp *= self.c_aus;
                if self.amp < HUELLE_ENDE {
                    self.amp = 0.0;
                }
            }
            _ => self.amp = 0.0,
        }
        self.amp
    }

    /// Wo ein Leser mit den Feldern `s` seine Aufnahme ansetzt (Bankframes bei gelesener Zeit 0).
    #[inline]
    fn anfang(rate: f64, zone: &Zone, lage: &Lage, s: &[f32]) -> f64 {
        let (start, a, b) = (
            f64::from(zone.start),
            f64::from(zone.schleife_a),
            f64::from(zone.schleife_b),
        );
        let stelle = match lage.ansatz {
            NATUERLICH => start,
            STICH if b > 0.0 => a + f64::from(s[S_ANTEIL]) * (b - a),
            BOGEN => (f64::from(zone.einsatz) + 0.06 * rate).min(if b > 0.0 {
                a
            } else {
                f64::from(zone.ende)
            }),
            _ => (f64::from(zone.einsatz) - f64::from(lage.vorlauf) * rate).max(start),
        };
        stelle + f64::from(s[S_VERSATZ]) * rate
    }

    /// Ein Leser für einen Takt: Zone wählen, Stelle rechnen, lesen. Gibt `false`, wenn die Aufnahme zu Ende ist.
    #[allow(clippy::too_many_arguments)]
    #[inline]
    fn lies(
        &self,
        q: Quelle,
        zone: &Zone,
        lage: &Lage,
        s: &[f32; SFELDER],
        x: [f64; 2],
        tempo_ziel: f64,
        g: [[f32; 2]; 2],
        aus: &mut [[f32; 2]; TAKT],
    ) -> bool {
        let rate = q.bank.rate;
        let anfang = Self::anfang(rate, zone, lage, s);
        let schritt_ein = zone.basis * f64::from(s[S_FEIN]) * (rate / f64::from(self.fs));
        lies_zone(q, zone, anfang, schritt_ein, x, tempo_ziel, g, aus)
    }

    /// Zeitverschiebung eines Sängers aus Schweben und Vibrato am Ende des Takts `t`, in Ausgabeframes.
    #[inline]
    fn verschiebung(&self, s: &[f32; SFELDER], bew: f32, t: f64) -> f32 {
        let je = f64::from(T / self.fs);
        let phase = |ab: f32, f: f64| sinus((t * f).fract() as f32 + ab);
        let ein = (t * je) as f32;
        let mut d = 0.0;
        if bew > 0.0 {
            // ±4 ct bei 0,29 Hz und ±3 ct bei 0,83 Hz als Zeitweg: ct · Cent / (2π·f)
            let weg = self.fs * CENT * std::f32::consts::FRAC_1_PI * 0.5;
            d = bew
                * glatt(ein * 2.0)
                * weg
                * (4.0 / 0.29 * phase(s[S_PHASE], 0.29 * je)
                    + 3.0 / 0.83 * phase(s[S_PHASE + 1], 0.83 * je));
        }
        if self.vib_hub > 0.0 {
            let eigen = 0.97 + 0.06 * s[S_PHASE + 1];
            d += self.vib_hub
                * glatt((ein - 0.25) * 1.6)
                * phase(s[S_PHASE + 2], f64::from(self.vib_schritt * eigen));
        }
        d
    }

    /// Alle klingenden Leser eines Takts auf `aus` addieren. Dazu, ob alles ausgespielt ist.
    #[allow(clippy::too_many_arguments)]
    fn lies_alle(
        &mut self,
        k: &mut [f32; KOPF],
        q: Quelle,
        weg: (f32, f32),
        ebene: f32,
        amp: f32,
        x: [f64; 2],
        tempo: [f64; 2],
    ) -> ([[f32; 2]; TAKT], bool) {
        let mut aus = [[0.0f32; 2]; TAKT];
        let t = f64::from(self.alter) + 1.0;
        let bew = k[K_IST + G_BEW];
        let (weg_unten, weg_rest) = {
            let u = weg.0.min(weg.1).floor();
            (u as usize, weg.1 - u)
        };
        let farben = blende(weg_rest.clamp(0.0, 1.0));
        let oberste = (q.bank.ebenen - 1) as f32;
        let e = ebene.clamp(0.0, 1.0) * oberste;
        let e_unten = e.floor().min((oberste - 1.0).max(0.0));
        let staerken = if oberste > 0.0 {
            blende(e - e_unten)
        } else {
            (1.0, 0.0)
        };
        // Sparen im Ausklang: Der dritte Sänger geht nach dem Loslassen in 0,4 s und die beiden anderen übernehmen
        // seine Leistung; ebenso geht die schwächere Ebene. Unter etwa −30 dB singt nur noch die Hauptaufnahme.
        let (spar, zweiter) = if self.stufe >= IM_AUSKLANG {
            let s = ((x[1] - self.los_w0) / (tempo[1].max(1.0e-6) * f64::from(self.fs))) as f32;
            (glatt(s * 2.5), glatt((amp - 0.015) * 33.0))
        } else {
            (0.0, 1.0)
        };
        let staerken = if spar > 0.0 && oberste > 0.0 {
            let (a, b) = staerken;
            if a >= b {
                (a + spar * (1.0 - a), b * (1.0 - spar))
            } else {
                (a * (1.0 - spar), b + spar * (1.0 - b))
            }
        } else {
            staerken
        };
        let mut leser = 0u8;
        let mut am_leben = 0u8;
        let mut lauteste = 0.0f32;
        let lagen_g = if self.blende < 1.0 {
            let (alt, neu) = blende(self.blende);
            [neu, alt]
        } else {
            [1.0, 0.0]
        };
        for j in 0..2 {
            let lage = self.lagen[j];
            let tempo_ziel = f64::from(k[K_STUFE + j]);
            let ersatz = if spar > 0.0 {
                let leistung = |i: usize| {
                    let s = K_SAENGER + (j * SAENGER_JE_LAGE + i) * SFELDER;
                    k[s + S_L] * k[s + S_L] + k[s + S_R] * k[s + S_R]
                };
                let dritter = leistung(2);
                let bleibt = (leistung(0) + leistung(1)).max(1.0e-9);
                (1.0 + dritter / bleibt * (1.0 - (1.0 - spar) * (1.0 - spar))).sqrt()
            } else {
                1.0
            };
            for i in 0..SAENGER_JE_LAGE {
                let nr = j * SAENGER_JE_LAGE + i;
                let ab = K_SAENGER + nr * SFELDER;
                let mut s = [0.0f32; SFELDER];
                s.copy_from_slice(&k[ab..ab + SFELDER]);
                let gw = K_GEWICHT + nr * 8;
                if s[S_L] + s[S_R] == 0.0
                    || (lagen_g[j] == 0.0 && k[gw..gw + 8].iter().all(|g| *g == 0.0))
                {
                    continue;
                }
                let d1 = self.verschiebung(&s, bew, t);
                k[ab + S_D] = d1;
                let xs = [
                    x[0] - lage.w0 + f64::from(s[S_D]) * tempo[0],
                    x[1] - lage.w0 + f64::from(d1) * tempo[1],
                ];
                let wogen = 1.0
                    + 0.28
                        * bew
                        * sinus(
                            (t * f64::from(0.17 * T / self.fs)).fract() as f32
                                + s[S_PHASE]
                                + 0.37 * i as f32,
                        );
                let einsatz = match i {
                    0 => ersatz,
                    1 => ersatz * zweiter,
                    _ => 1.0 - spar,
                };
                let grund = lagen_g[j] * amp * wogen * einsatz;
                for n in 0..4usize {
                    // Platz n: Bit 0 Ebene, Bit 1 Artikulation; gerade Nummern liegen immer auf dem geraden Platz.
                    let p = weg_unten + (((n >> 1) + weg_unten) & 1);
                    let en = e_unten as usize + (((n & 1) + e_unten as usize) & 1);
                    let g = grund
                        * if p == weg_unten { farben.0 } else { farben.1 }
                        * if en == e_unten as usize {
                            staerken.0
                        } else {
                            staerken.1
                        };
                    let g = if g < LEISE { 0.0 } else { g };
                    let vorher = [k[gw + 2 * n], k[gw + 2 * n + 1]];
                    if g == 0.0 && vorher == [0.0, 0.0] {
                        continue;
                    }
                    let gruppe = s[S_GRUPPE] as usize;
                    let nummer = q.bank.zonennummer(
                        gruppe,
                        q.bank.art_am_weg(p),
                        en,
                        usize::from(lage.wechsel) % q.bank.wechsel,
                        usize::from(lage.quelle),
                    );
                    let Some(mut zone) = q.bank.zone(nummer) else {
                        continue;
                    };
                    if s[S_VERSCHIEBUNG] != 0.0 {
                        let n = if s[S_VERSCHIEBUNG] > 0.0 {
                            zone.hoch
                        } else {
                            zone.tief
                        };
                        zone = q.bank.zone(n).unwrap_or(zone);
                    }
                    let nachher = [g * s[S_L] * zone.pegel, g * s[S_R] * zone.pegel];
                    leser += 1;
                    if nr == 0 && g > lauteste {
                        (lauteste, self.zone) = (g, nummer);
                    }
                    let lebt = self.lies(
                        q,
                        zone,
                        &lage,
                        &s,
                        xs,
                        tempo_ziel,
                        [vorher, nachher],
                        &mut aus,
                    );
                    am_leben += u8::from(lebt);
                    let halt = if lebt { nachher } else { [0.0, 0.0] };
                    k[gw + 2 * n] = halt[0];
                    k[gw + 2 * n + 1] = halt[1];
                }
            }
        }
        self.leser = leser;
        (aus, leser > 0 && am_leben == 0)
    }

    /// Die Loslass-Aufnahme: klingt neben dem Ausklang und trägt ihr eigenes Ende. `true`, solange sie klingt.
    fn lies_loslassen(
        &mut self,
        k: &[f32; KOPF],
        q: Quelle,
        ebene: f32,
        x: [f64; 2],
        aus: &mut [[f32; 2]; TAKT],
    ) -> bool {
        let Some(art) = q.bank.loslassen else {
            return false;
        };
        if self.los_pegel <= LEISE {
            return false;
        }
        let mut s = [0.0f32; SFELDER];
        s.copy_from_slice(&k[K_SAENGER..K_SAENGER + SFELDER]);
        let lage = Lage {
            ansatz: NATUERLICH,
            ..self.lagen[0]
        };
        let e = (ebene.clamp(0.0, 1.0) * (q.bank.ebenen - 1) as f32).round() as usize;
        let nummer = q.bank.zonennummer(
            s[S_GRUPPE] as usize,
            usize::from(art),
            e,
            usize::from(lage.wechsel) % q.bank.wechsel,
            usize::from(lage.quelle),
        );
        let Some(zone) = q.bank.zone(nummer) else {
            return false;
        };
        let g = [
            self.los_pegel * s[S_L] * zone.pegel,
            self.los_pegel * s[S_R] * zone.pegel,
        ];
        let xs = [x[0] - self.los_w0, x[1] - self.los_w0];
        self.lies(q, zone, &lage, &s, xs, self.tempo, [g, g], aus)
    }

    /// Der Konsonant vor dem Vokal: Rauschen durch ein Band („T“) oder zwei („H“), je Seite für sich. Er liegt vor den
    /// Filtern des Tons und folgt darum Öffnen, Anschlag und Pegel wie der Vokal; der Anstieg gilt nur für den Vokal.
    /// Echtzeit-fest: höchstens acht Filterschritte und vier `tan` je Takt, und nur [`SILBE_S`] lang.
    fn sprich(&self, k: &mut [f32; KOPF], aus: &mut [[f32; 2]; TAKT]) {
        const BAENDER: [(f32, f32, f32); 3] = [
            (900.0, 1_800.0, 0.56),
            (2_400.0, 7_000.0, 0.7),
            (2_600.0, 8_500.0, 1.0),
        ];
        let fs = self.fs;
        let t = self.alter as f32 * T / fs;
        if t >= SILBE_S {
            k[K_SILBE] = 0.0;
            return;
        }
        let ist_t = k[K_SILBE + 1] >= SILBE_T;
        let g0 = k[K_SILBE] * silbenhuelle(ist_t, t);
        let dg = (k[K_SILBE] * silbenhuelle(ist_t, t + T / fs) - g0) * (1.0 / T);
        // Das Rauschen hängt nur an der Saat und am Takt: live und im Render dasselbe.
        let mut z = misch(self.saat ^ self.alter.wrapping_mul(0x9E37_79B9)) | 1;
        let mut rauschen = || {
            z ^= z << 13;
            z ^= z >> 17;
            z ^= z << 5;
            z as i32 as f32 * (1.0 / 2_147_483_648.0)
        };
        let roh: [[f32; 2]; TAKT] = std::array::from_fn(|_| [rauschen(), rauschen()]);
        let koeff = |hz: f32| {
            svf_koeff(
                (std::f32::consts::PI * hz.min(0.45 * fs) / fs).tan(),
                std::f32::consts::SQRT_2,
            )
        };
        let gewaehlt = if ist_t { &BAENDER[2..] } else { &BAENDER[..2] };
        for (b, (unten, oben, gewicht)) in gewaehlt.iter().enumerate() {
            let (hoch, tief) = (koeff(*unten), koeff(*oben));
            let ab = K_SILBE + 2 + 8 * b;
            let (mut zh, mut zt) = ([0.0f32; 4], [0.0f32; 4]);
            zh.copy_from_slice(&k[ab..ab + 4]);
            zt.copy_from_slice(&k[ab + 4..ab + 8]);
            let mut g = g0 * gewicht;
            for (x, aus) in roh.iter().zip(aus.iter_mut()) {
                g += dg * gewicht;
                let (band, unter) = svf(&mut zh, *x, hoch);
                let y = [0, 1].map(|i| x[i] - std::f32::consts::SQRT_2 * band[i] - unter[i]);
                let (_, y) = svf(&mut zt, y, tief);
                aus[0] += g * y[0];
                aus[1] += g * y[1];
            }
            k[ab..ab + 4].copy_from_slice(&zh);
            k[ab + 4..ab + 8].copy_from_slice(&zt);
        }
    }

    /// „M“: wie lange der Mund zu bleibt und wie lange er sich öffnet, in Sekunden. Ein kurz gespielter Ton richtet sich
    /// nach dem Takt, beides höchstens ein Zweiunddreißigstel: Auf Sechzehnteln ist der Vokal beim Loslassen offen, auf
    /// Achteln ab der Hälfte. Ein gehaltener Ton behält sein langes Summen.
    fn mundzeiten(&self) -> (f32, f32) {
        if self.lagen[0].ansatz != STICH {
            return (SUMMEN_S, LIPPEN_S);
        }
        let grenze = T / (32.0 * self.takt_dx * self.fs);
        (SUMMEN_S.min(grenze), LIPPEN_S.min(grenze))
    }

    /// „M“: Der Ton beginnt mit geschlossenem Mund, als sein eigener Vokal unter [`SUMMEN_HZ`], und geht dann auf: Die
    /// Grenze steigt, während der offene Ton darüber einblendet. Danach ist er Bit für Bit der offene und der Filter
    /// aus. Echtzeit-fest: ein Filter, ein `tan` und ein `exp2` je Takt, nur in den ersten 180 ms.
    fn summe(&self, k: &mut [f32; KOPF], aus: &mut [[f32; 2]; TAKT]) {
        let fs = self.fs;
        let (zu_s, auf_s) = (k[K_MUND], k[K_MUND + 1]);
        let auf = |t: f32| glatt((t - zu_s) / auf_s);
        let t = self.alter as f32 * T / fs;
        let (a, b) = (auf(t), auf(t + T / fs));
        if a >= 1.0 {
            k[K_SILBE] = 0.0;
            return;
        }
        let hz = SUMMEN_HZ * (LIPPEN_OKT * a).exp2();
        let koeff = svf_koeff(
            (std::f32::consts::PI * hz.min(0.45 * fs) / fs).tan(),
            std::f32::consts::SQRT_2,
        );
        let mut z = [0.0f32; 4];
        z.copy_from_slice(&k[K_SILBE + 2..K_SILBE + 6]);
        let mut zu = k[K_SILBE] * (1.0 - a);
        let d = k[K_SILBE] * (a - b) * (1.0 / T);
        for x in aus.iter_mut() {
            zu += d;
            let (_, tief) = svf(&mut z, *x, koeff);
            for i in 0..2 {
                x[i] += zu * (SUMMEN_PEGEL * tief[i] - x[i]);
            }
        }
        k[K_SILBE + 2..K_SILBE + 6].copy_from_slice(&z);
    }

    /// „Luft“: Glanz über 5 kHz aus dem Ton selbst. Das Band von 2,5 bis 5 kHz geht durch die gerade Kennlinie `x²/(|x| +
    /// e)`, die seine Teiltöne eine Oktave höher legt; dazu kommt Rauschen mit der Hülle desselben Bands. Beides liegt
    /// zwischen 5 und 11 kHz und vor den Filtern des Tons: „Öffnen“ schließt auch die Luft.
    fn hauche(&self, k: &mut [f32; KOPF], aus: &mut [[f32; 2]; TAKT]) {
        let fs = self.fs;
        let koeff = |hz: f32| {
            svf_koeff(
                (std::f32::consts::PI * hz.min(0.45 * fs) / fs).tan(),
                std::f32::consts::SQRT_2,
            )
        };
        let (unten, mitte, oben) = (koeff(2_500.0), koeff(5_000.0), koeff(11_000.0));
        let hoch = |z: &mut [f32; 4], x: [f32; 2], a: [f32; 3]| {
            let (band, tief) = svf(z, x, a);
            [0, 1].map(|i| x[i] - std::f32::consts::SQRT_2 * band[i] - tief[i])
        };
        let mut z = [[0.0f32; 4]; 4];
        for (i, z) in z.iter_mut().enumerate() {
            z.copy_from_slice(&k[K_LUFT + 4 * i..K_LUFT + 4 * i + 4]);
        }
        let mut huelle = [k[K_LUFT + 16], k[K_LUFT + 17]];
        let c = 1.0 / (0.005 * fs);
        let g = LUFT_STARK * k[K_IST + G_LUFT];
        let mut saat = misch(self.saat ^ 0x1F7A_0001 ^ self.alter.wrapping_mul(0x9E37_79B9)) | 1;
        for x in aus.iter_mut() {
            let b = hoch(&mut z[0], *x, unten);
            let (_, b) = svf(&mut z[1], b, mitte);
            let neu = [0, 1].map(|i| {
                saat ^= saat << 13;
                saat ^= saat >> 17;
                saat ^= saat << 5;
                huelle[i] += c * (b[i].abs() - huelle[i]);
                let rauschen = saat as i32 as f32 * (1.0 / 2_147_483_648.0);
                b[i] * b[i] / (b[i].abs() + 1.0) + LUFT_RAUSCHEN * huelle[i] * rauschen
            });
            let y = hoch(&mut z[2], neu, mitte);
            let (_, y) = svf(&mut z[3], y, oben);
            x[0] += g * y[0];
            x[1] += g * y[1];
        }
        for (i, z) in z.iter().enumerate() {
            for (k, z) in k[K_LUFT + 4 * i..K_LUFT + 4 * i + 4].iter_mut().zip(z) {
                *k = ohne_rest(*z);
            }
        }
        k[K_LUFT + 16] = ohne_rest(huelle[0]);
        k[K_LUFT + 17] = ohne_rest(huelle[1]);
    }

    /// Ein Kontrolltakt: sechzehn Frames in den Puffer.
    fn takt(&mut self, k: &mut [f32; KOPF], q: Quelle) {
        if self.auftrag != 0 {
            self.beginne(k, q.bank);
        }
        let weg = self.gleite(k, q.bank);
        let amp = self.huelle();
        self.biss = ohne_rest(self.biss * self.c_biss);
        self.fh = ohne_rest(self.fh * self.c_ab);
        // Zeit: beim Gleiten Trapezregel über den Takt.
        let t0 = self.tempo;
        if self.gleit_x < 1.0 {
            self.gleit_x = (self.gleit_x + self.gleit_dx).min(1.0);
            self.tempo = self.tempo_bei(self.tonhoehe());
        }
        let x = [
            self.zeit,
            self.zeit + (t0 + self.tempo) * (0.5 * TAKT as f64),
        ];
        self.zeit = x[1];
        if self.blende < 1.0 {
            self.blende = (self.blende + T / (0.06 * self.fs)).min(1.0);
        }
        let staerke = (k[K_IST + G_STAERKE] + self.v_staerke + 0.45 * self.biss).clamp(0.0, 1.0);
        // Solisten: eine Ebene je Anschlag, der Rest der Stärke färbt den Tiefpass.
        let (ebene, dunkler) = if q.bank.solist {
            let (n, oben) = (q.bank.ebenen as f32, (q.bank.ebenen as f32 - 1.0).max(1.0));
            if self.alter == 0 {
                k[K_NIVEAU + 1] = (staerke * n).floor().min(n - 1.0) / oben;
            }
            (
                k[K_NIVEAU + 1],
                1.4 * ((staerke * n - k[K_NIVEAU + 1] * oben).min(1.0) - 1.0),
            )
        } else {
            (staerke, 0.0)
        };
        let (mut aus, ausgespielt) = self.lies_alle(k, q, weg, ebene, amp, x, [t0, self.tempo]);
        let los_klingt = self.stufe >= IM_AUSKLANG && self.lies_loslassen(k, q, ebene, x, &mut aus);
        // Ein Schlag oder ein gezupfter Ton hat keine Schleife und wird oft nie losgelassen: Ist seine Aufnahme zu Ende,
        // gibt er den Platz frei, statt still weiterzulaufen. Steht noch eine Loslass-Aufnahme aus, wartet er auf das
        // Ende der Note.
        let verklungen = self.stufe == IM_AUSKLANG && self.amp == 0.0;
        let los_steht_aus =
            self.stufe < IM_AUSKLANG && self.los_regler > 0.0 && q.bank.loslassen.is_some();
        if self.stufe < IM_REST && (verklungen || (ausgespielt && !los_steht_aus)) && !los_klingt {
            self.stufe = IM_REST;
            self.rest = REST_TAKTE;
        }
        if k[K_SILBE] > 0.0 {
            if k[K_SILBE + 1] >= SILBE_M {
                self.summe(k, &mut aus);
            } else {
                self.sprich(k, &mut aus);
            }
        }
        if k[K_IST + G_LUFT] > 0.0 {
            self.hauche(k, &mut aus);
        }
        self.forme(k, &aus, staerke, dunkler);
        self.alter = self.alter.wrapping_add(1);
        if self.stufe == IM_REST {
            self.rest = self.rest.saturating_sub(1);
            if self.rest == 0 {
                let puffer: [f32; 2 * TAKT] = std::array::from_fn(|i| k[K_PUFFER + i]);
                self.verstumme(k);
                k[K_PUFFER..K_PUFFER + 2 * TAKT].copy_from_slice(&puffer);
            }
        }
    }

    /// Körper, Hochpass, Tiefpass, Breite, Pegel; schreibt den Taktpuffer.
    fn forme(&mut self, k: &mut [f32; KOPF], ein: &[[f32; 2]; TAKT], staerke: f32, dunkler: f32) {
        let fs = self.fs;
        let frisch = k[K_KOEF + 10] < 0.0;
        let hz = |okt: f32| okt.clamp(4.0, 14.3).exp2().min(0.45 * fs);
        let grenze = |okt: f32| (std::f32::consts::PI * hz(okt) / fs).tan();
        let okt = k[K_IST + G_OKT] + self.fh * self.fh_okt + 1.2 * self.biss + dunkler;
        let res = k[K_IST + G_K];
        let mut koef = [0.0f32; 9];
        koef.copy_from_slice(&k[K_KOEF..K_KOEF + 9]);
        let mut ziel = koef;
        if frisch || okt != k[K_KOEF + 10] || res != k[K_KOEF + 11] {
            self.tiefpass_hz = hz(okt);
            let g = grenze(okt);
            ziel[..3].copy_from_slice(&svf_koeff(g, res));
            ziel[3..6].copy_from_slice(&svf_koeff(g, 1.847_759));
            k[K_KOEF + 10] = okt.max(0.0);
            k[K_KOEF + 11] = res;
        }
        if frisch || k[K_IST + G_HP] != k[K_KOEF + 12] {
            ziel[6..].copy_from_slice(&svf_koeff(
                grenze(k[K_IST + G_HP]),
                std::f32::consts::SQRT_2,
            ));
            k[K_KOEF + 12] = k[K_IST + G_HP];
        }
        if frisch {
            koef = ziel;
        }
        // Lauter gesungen ist lauter: 9 dB zwischen leise und laut; dazu der Biss.
        let rest = if self.stufe == IM_REST {
            f32::from(self.rest.saturating_sub(1)) / f32::from(REST_TAKTE)
        } else {
            1.0
        };
        let niveau = k[K_IST + G_PEGEL]
            * self.v_pegel
            * ((staerke - 1.0) * 1.495).exp2()
            * (1.0 + 0.5 * self.biss)
            * rest;
        let pegel = if self.alter == 0 { niveau } else { k[K_NIVEAU] };
        k[K_NIVEAU] = niveau;
        let warm = k[K_IST + G_WARM];
        let pol = |hz: f32| {
            let x = std::f32::consts::TAU * hz / fs;
            x / (1.0 + 0.5 * x)
        };
        let kette = Kette {
            c_warm: pol(280.0),
            warm: 0.9 * warm,
            norm: 1.0 - 0.17 * warm,
            c_seite: pol(130.0),
            breite: k[K_IST + G_BREITE],
            pegel,
            dpegel: (niveau - pegel) * (1.0 / T),
        };
        let mut z = [0.0f32; 16];
        z.copy_from_slice(&k[K_FILTER..K_FILTER + 16]);
        let mut aus = [[0.0f32; 2]; TAKT];
        if koef == ziel {
            kette.rechne::<false>(ein, &mut aus, &mut z, koef, [0.0; 9]);
        } else {
            let mut d = [0.0f32; 9];
            for i in 0..9 {
                d[i] = (ziel[i] - koef[i]) * (1.0 / T);
            }
            kette.rechne::<true>(ein, &mut aus, &mut z, koef, d);
        }
        for (p, x) in k[K_PUFFER..K_PUFFER + 2 * TAKT]
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(&aus)
        {
            *p = *x;
        }
        for z in &mut z {
            if z.abs() < 1.0e-15 {
                *z = 0.0;
            }
        }
        k[K_KOEF..K_KOEF + 9].copy_from_slice(&ziel);
        k[K_FILTER..K_FILTER + 16].copy_from_slice(&z);
        // Ein ungültiger Zustand endet still, statt weiterzuwandern.
        if !k[K_PUFFER..K_PUFFER + 2 * TAKT]
            .iter()
            .sum::<f32>()
            .is_finite()
        {
            self.verstumme(k);
        }
    }
}
