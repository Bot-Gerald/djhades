//! Lange Aufnahmen in Abschnitten: Ein ganzes Stück passt weder in das Analysefenster noch in den Haushalt. Jeder Abschnitt
//! bekommt Umgebung vorn und hinten, geschnitten wird an der leisesten Stelle, und über die Naht läuft eine kurze Blende.
//! Tonart und Pegelausgleich gelten für alle Abschnitte gemeinsam, sonst spränge die Stimme an der Naht.

use super::vorrat::{Vorrat, feste_tonlage, schluss};
use super::{Abgebrochen, Befund, Stimmwahl, Teil, forme_teil, linienschritt, zug};

/// So lang ist ein Abschnitt höchstens.
const ABSCHNITT_S: f64 = 45.0;
/// Umgebung davor: Einschwingen der Hüllkurven und ein ganzer Takt für die Schnipsel.
const DAVOR_S: f64 = 2.5;
const DANACH_S: f64 = 1.0;
/// In diesem Stück vor dem Abschnittsende wird die leiseste Stelle gesucht.
const SUCHE_S: f64 = 10.0;
const NAHT_S: f64 = 0.02;

/// Nimmt Stereo-PCM (verschachtelt) in Reihenfolge entgegen.
type Schreiber<'a, E> = &'a mut dyn FnMut(&[f32]) -> Result<(), E>;

/// Formt `frames` Frames. `lies(von, anzahl)` gibt Stereo-PCM (verschachtelt), `schreibe` nimmt es in Reihenfolge entgegen;
/// ohne `schreibe` wird nur die Melodie gelesen. `fenster_max` ist das größte Stück, das `lies` auf einmal gibt.
pub fn forme_lang<E: From<Abgebrochen>>(
    frames: u64,
    abtastrate: u32,
    fenster_max: u64,
    wahl: &Stimmwahl,
    lies: &mut dyn FnMut(u64, u64) -> Result<Vec<f32>, E>,
    mut schreibe: Option<Schreiber<'_, E>>,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<Befund, E> {
    let wahl = wahl.sauber();
    let fs = f64::from(abtastrate);
    let je = linienschritt(abtastrate) as u64;
    let f = |s: f64| (s * fs) as u64;
    let nach = DANACH_S + if wahl.sog > 0.001 { wahl.sog_s() } else { 0.0 };
    let laenge = f(ABSCHNITT_S)
        .min(fenster_max.saturating_sub(f(DAVOR_S + nach)))
        .max(f(3.0));
    let naht = f(NAHT_S).max(1);
    let mut alles = Teil::default();
    let mut lage = feste_tonlage(&wahl);
    let mut ausgleich = None;
    // Der Auslauf des vorigen Abschnitts über die Naht.
    let mut auslauf: Vec<f32> = Vec::new();
    let mut von = 0u64;
    while von < frames {
        let ab = von.saturating_sub(f(DAVOR_S)) / je * je;
        // Ein kurzer Rest hinge allein: Dann nimmt ihn dieser Abschnitt mit.
        let plan = if frames - von <= laenge {
            frames
        } else {
            von + laenge
        };
        let bis_gelesen = (plan + f(nach)).min(frames).min(ab + fenster_max);
        let pcm = lies(ab, bis_gelesen - ab)?;
        let da = ab + (pcm.len() / 2) as u64;
        if da <= von {
            break;
        }
        let ende = plan.min(da);
        let bis = if ende >= frames || da < bis_gelesen {
            ende
        } else {
            leiseste_stelle(
                &pcm,
                ab,
                ende.saturating_sub(f(SUCHE_S)).max(von + je),
                ende,
                abtastrate,
            ) / je
                * je
        };
        let (anteil_von, anteil) = (
            von as f32 / frames as f32,
            (bis - von) as f32 / frames as f32,
        );
        let mut teil_weiter = |p: f32| weiter(anteil_von + p * anteil);
        let innen = |x: u64| ((x - ab) * 2) as usize;
        alles.bild[0].miss(pcm.get(innen(von)..innen(bis)).unwrap_or(&[]), abtastrate);
        if let Some(schreibe) = schreibe.as_mut() {
            let hier = wahl.ab(ab as f64 / fs);
            let mut vorrat = Vorrat::untersuche(pcm, abtastrate, &mut |p| teil_weiter(p * 0.55))?;
            zug::lege(&mut vorrat.spur.marken, &hier.zuege, abtastrate as f32);
            let mut teil = forme_teil(
                &vorrat,
                &vorrat.spur,
                &hier,
                &mut lage,
                &mut ausgleich,
                &mut teil_weiter,
            )?;
            drop(vorrat);
            let kopf = innen(von);
            let blende = (auslauf.len() / 2) as f32;
            for (i, x) in auslauf.iter().enumerate() {
                if let Some(z) = teil.stereo.get_mut(kopf + i) {
                    let g = ((i / 2) as f32 + 0.5) / blende;
                    *z = *x * (1.0 - g) + *z * g;
                }
            }
            let ende = innen(bis).min(teil.stereo.len());
            schreibe(&teil.stereo[kopf.min(ende)..ende])?;
            alles.bild[1].miss(&teil.stereo[kopf.min(ende)..ende], abtastrate);
            auslauf = if bis < frames {
                teil.stereo[ende..(ende + 2 * naht as usize).min(teil.stereo.len())].to_vec()
            } else {
                Vec::new()
            };
            alles.nimm(&teil, ab, von, bis, je);
        } else {
            let teil = Vorrat::untersuche(pcm, abtastrate, &mut teil_weiter)?.linie;
            alles.nimm(&teil, ab, von, bis, je);
        }
        if bis <= von {
            break;
        }
        von = bis;
    }
    Ok(schluss(&alles, lage, ausgleich, &wahl, abtastrate))
}

/// Der leiseste Fleck von 40 ms zwischen `von` und `bis` (Frames der Aufnahme); `ab` ist Frame 0 des Puffers.
fn leiseste_stelle(pcm: &[f32], ab: u64, von: u64, bis: u64, fs: u32) -> u64 {
    let n = (fs as usize / 50).max(1);
    let (a, b) = ((von - ab) as usize, (bis - ab) as usize);
    let summe = |i: usize| -> f32 {
        pcm.get(i * 2..(i + 2 * n) * 2)
            .map_or(f32::MAX, |x| x.iter().map(|v| v * v).sum())
    };
    let ort = (a..b.max(a + 1))
        .step_by(n)
        .min_by(|x, y| summe(*x).total_cmp(&summe(*y)))
        .unwrap_or(b);
    ab + (ort + n).min(b) as u64
}
