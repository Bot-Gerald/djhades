//! „Sing es ein, spiel es als Chor“: Aus einer Aufnahme singen bis acht.
//!
//! Der erste Sänger ist der Ton, wie er ist. Jeder weitere liest dieselbe Stimme aus einer kurzen Leitung: wenige
//! Hundertstel später, auf seinem eigenen Platz im Bild. Seine Stelle in der Leitung wandert, und wer an einer Leitung
//! entlanggeht, singt höher oder tiefer: langsam um sieben bis vierzehn Cent, dazu ein eigenes leichtes Vibrato. Kein
//! Sänger schwebt im Takt eines anderen; alles kommt aus der Saat des Tons, darum klingt ein Render wie live.

use super::probenspiel::{glatt, los, misch};
use crate::audio::klangbank::TAKT;

/// So viele singen höchstens neben dem ersten.
const ANDERE: usize = 7;
/// Länge der Leitung in Frames (85 ms bei 48 kHz); eine Zweierpotenz.
const RING: usize = 4096;
const MASKE: usize = RING - 1;

const G_FUELLE: usize = 0; // wie weit die Leitung eingeblendet ist
const G_NORM: usize = 1; // Ausgleich der Lautheit am Ende des letzten Takts
const G_JE_TAKT: usize = 2; // Sekunden je Takt
const GEMEINSAM: usize = 3;

// Je Sänger.
const S_LINKS: usize = 0; // Pegel am Ende des letzten Takts
const S_RECHTS: usize = 1;
const S_ORT: usize = 2; // Verzögerung am Ende des letzten Takts (Frames)
const S_MITTE: usize = 3; // mittlere Verzögerung
const S_WEITE: usize = 4; // so weit wandert er (Frames)
const S_LAGE: usize = 5; // Stand der Wanderung, 0 bis 1
const S_TEMPO: usize = 6; // Umläufe je Takt
const S_VIBRATO: usize = 7; // dasselbe für das Vibrato
const S_VIBLAGE: usize = 8;
const S_VIBTEMPO: usize = 9;
const S_STAERKE: usize = 10;
const JE_SAENGER: usize = 11;

const KOPF: usize = GEMEINSAM + ANDERE * JE_SAENGER;
/// So viele Werte der Leitung eines Tons braucht der Chor.
pub(super) const WERTE: usize = KOPF + RING;

/// Wer wann einsetzt (0 früh, 6 spät), in der Reihenfolge, in der die Sänger dazukommen: Zwei liegen nie dicht beieinander.
const REIHE: [u8; ANDERE] = [3, 6, 1, 4, 0, 5, 2];
/// Ein Cent als Verhältnis.
const CENT: f32 = std::f32::consts::LN_2 / 1200.0;
/// Näher als so viele Frames liest niemand: Die Zwischenwerte brauchen zwei Nachbarn.
const NAH: f32 = 3.0;

/// Wo der Sänger `j` von `andere` im Bild steht (−1 links, 1 rechts): gleichmäßig um den ersten herum.
fn platz_im_bild(j: usize, andere: usize) -> f32 {
    match andere {
        0 | 1 => 0.0,
        2 => 1.1 * j as f32 - 0.55,
        _ => 1.7 * j as f32 / (andere - 1) as f32 - 0.85,
    }
}

/// Der Chor setzt ein, am Anschlag (`frisch`) oder mitten im Ton. Gibt, wie viele Takte die Letzten hinter dem Ende der
/// Aufnahme noch singen.
pub(super) fn beginne(z: &mut [f32; WERTE], fs: f32, saat: u32, frisch: bool) -> u8 {
    z.fill(0.0);
    // Mitten im Ton füllt sich die Leitung weich.
    z[G_FUELLE] = f32::from(u8::from(frisch));
    z[G_NORM] = if frisch { 0.0 } else { 1.0 };
    let je_takt = TAKT as f32 / fs;
    z[G_JE_TAKT] = je_takt;
    let tau = std::f32::consts::TAU;
    // Bei hohen Raten reicht die Leitung nicht für dieselbe Zeit: Dann rückt alles zusammen.
    let eng = ((RING - 4 * TAKT) as f32 / (0.065 * fs)).min(1.0) * fs;
    let mut spaeteste = 0.0f32;
    for (j, s) in z[GEMEINSAM..KOPF]
        .as_chunks_mut::<JE_SAENGER>()
        .0
        .iter_mut()
        .enumerate()
    {
        let saat = misch(saat ^ (j as u32 + 1).wrapping_mul(0x51AE_0F2D));
        let tempo = 0.13 + 0.13 * los(saat, 1);
        let cent = 7.0 + 7.0 * los(saat, 2);
        let vib_tempo = 4.7 + 1.5 * los(saat, 3);
        let vib_cent = 3.0 + 4.0 * los(saat, 4);
        let reihe = f32::from(REIHE[j % ANDERE]);
        let einsatz = 0.008 + 0.034 * (reihe + 0.9 * los(saat, 5)) / ANDERE as f32;
        s[S_WEITE] = eng * cent * CENT / (tau * tempo);
        s[S_VIBRATO] = eng * vib_cent * CENT / (tau * vib_tempo);
        s[S_MITTE] = NAH + eng * einsatz + s[S_WEITE] + s[S_VIBRATO];
        s[S_TEMPO] = tempo * je_takt;
        s[S_VIBTEMPO] = vib_tempo * je_takt;
        s[S_LAGE] = los(saat, 6);
        s[S_VIBLAGE] = los(saat, 7);
        s[S_STAERKE] = 0.8 + 0.2 * los(saat, 8);
        s[S_ORT] = s[S_MITTE] + s[S_WEITE] * (tau * s[S_LAGE]).sin();
        spaeteste = spaeteste.max(s[S_MITTE] + s[S_WEITE] + s[S_VIBRATO]);
    }
    (spaeteste / TAKT as f32).ceil().clamp(1.0, 254.0) as u8 + 1
}

/// Ein Takt: legt `x` in die Leitung und gibt die Sänger bis `ziel` dazu. `alter` zählt die Takte des Tons, `c` ist der
/// Anteil, um den ein Pegel je Takt nachzieht. Gibt `false`, sobald nur noch der erste singt.
pub(super) fn takt(
    z: &mut [f32; WERTE],
    alter: u32,
    ziel: u8,
    c: f32,
    x: &mut [[f32; 2]; TAKT],
) -> bool {
    const T32: f32 = TAKT as f32;
    let (kopf, ring) = z.split_at_mut(KOPF);
    let Some(ring) = ring.first_chunk_mut::<RING>() else {
        return false;
    };
    let (gemeinsam, saenger) = kopf.split_at_mut(GEMEINSAM);
    let ab = (alter as usize).wrapping_mul(TAKT) & MASKE;
    let mut fuelle = gemeinsam[G_FUELLE];
    let voller = gemeinsam[G_JE_TAKT] * (100.0 / T32); // in zehn Millisekunden ganz da
    for (i, f) in x.iter().enumerate() {
        fuelle = (fuelle + voller).min(1.0);
        ring[(ab + i) & MASKE] = 0.5 * (f[0] + f[1]) * fuelle;
    }
    gemeinsam[G_FUELLE] = fuelle;

    let andere = usize::from(ziel.clamp(1, ANDERE as u8 + 1)) - 1;
    // Niemand beginnt einen Ton schon mit Vibrato.
    let vibrato = glatt(alter as f32 * gemeinsam[G_JE_TAKT] * (1.0 / 0.7));
    let tau = std::f32::consts::TAU;
    let mut energie = 1.0f32;
    for (j, s) in saenger
        .as_chunks_mut::<JE_SAENGER>()
        .0
        .iter_mut()
        .enumerate()
    {
        let (links, rechts) = if j < andere {
            let bogen = std::f32::consts::FRAC_PI_4 * (1.0 + platz_im_bild(j, andere));
            let g = std::f32::consts::SQRT_2 * s[S_STAERKE];
            (g * bogen.cos(), g * bogen.sin())
        } else {
            (0.0, 0.0)
        };
        let (l0, r0) = (s[S_LINKS], s[S_RECHTS]);
        if j >= andere && l0.max(r0) < 1.0e-4 {
            (s[S_LINKS], s[S_RECHTS]) = (0.0, 0.0);
            continue;
        }
        // Am Anschlag stehen die Pegel sofort: Da ist noch nichts in der Leitung, was knacken könnte.
        let zieht = if alter == 0 { 1.0 } else { c };
        let (l1, r1) = (l0 + zieht * (links - l0), r0 + zieht * (rechts - r0));
        (s[S_LINKS], s[S_RECHTS]) = (l1, r1);
        energie += 0.5 * (l1 * l1 + r1 * r1);

        let weiter = |lage: f32, um: f32| (lage + um) - (lage + um).floor();
        s[S_LAGE] = weiter(s[S_LAGE], s[S_TEMPO]);
        s[S_VIBLAGE] = weiter(s[S_VIBLAGE], s[S_VIBTEMPO]);
        let ort = s[S_MITTE]
            + s[S_WEITE] * (tau * s[S_LAGE]).sin()
            + vibrato * s[S_VIBRATO] * (tau * s[S_VIBLAGE]).sin();
        let ort = ort.clamp(NAH, (RING - 2 * TAKT) as f32);
        let (d0, je) = (s[S_ORT], (ort - s[S_ORT]) * (1.0 / T32));
        s[S_ORT] = ort;
        let (dl, dr) = ((l1 - l0) * (1.0 / T32), (r1 - r0) * (1.0 / T32));
        for (i, f) in x.iter_mut().enumerate() {
            let n = (i + 1) as f32;
            let stelle = i as f32 - (d0 + je * n);
            let ganz = stelle.floor();
            let t = stelle - ganz;
            // Vier Nachbarn (Catmull und Rom); die Leitung ist ein Kreis, also stimmt jeder Index.
            let p = (ab as i32).wrapping_add(ganz as i32).wrapping_sub(1) as usize;
            let [a, b, c, d] = [0usize, 1, 2, 3].map(|k| ring[p.wrapping_add(k) & MASKE]);
            let y = b + 0.5
                * t
                * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)));
            f[0] += y * (l0 + dl * n);
            f[1] += y * (r0 + dr * n);
        }
    }

    // Gleich laut, ob einer singt oder acht.
    let norm = 1.0 / energie.sqrt();
    let vorher = if gemeinsam[G_NORM] > 0.0 {
        gemeinsam[G_NORM]
    } else {
        norm
    };
    gemeinsam[G_NORM] = norm;
    let je = (norm - vorher) * (1.0 / T32);
    for (i, f) in x.iter_mut().enumerate() {
        let g = vorher + je * (i + 1) as f32;
        *f = [f[0] * g, f[1] * g];
    }
    andere > 0 || energie > 1.0
}
