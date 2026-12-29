//! „Aglaope“ — eine Gesangsaufnahme umformen.
//!
//! Analyse-Pfad: läuft nur in einem Worker und schreibt nichts. Herein kommt das Stereo-PCM eines Clipbereichs, heraus
//! kommt gleich langes Stereo-PCM. Dekodieren, abgeleitete Datei und Route stehen in
//! `server/stimme.rs`.
//!
//! Reihenfolge: Untersuchen → gezogene Töne auf die Marken (`zug.rs`) → Leitstimme, Harmonien, Kunststimme → Lautheit
//! angleichen → Zischlautbremse → Farbe → Taktschnipsel → Sog → Doppler → trockener Anteil → Spitzenschutz.

mod effekte;
pub mod kern;
mod klangbild;
mod lagen;
mod lang;
mod presets;
mod toene;
mod vorrat;
mod wahl;
mod zug;

pub use kern::Abgebrochen;
pub use lang::forme_lang;
pub use presets::katalog;
pub use vorrat::Vorrat;
pub use wahl::{Art, Farbe, Skala, Stimmwahl};
/// Außerhalb setzt nur eine Probe Züge von Hand; sonst kommen sie im Auftrag.
#[cfg(test)]
pub use zug::Zug;

use kern::{Stimmspur, Werte};

/// Rahmen je Sekunde der Melodielinie in der Antwort.
const LINIE_HZ: f32 = 50.0;
/// Die Saat steht fest: gleicher Auftrag, gleiche Datei.
const SAAT: u32 = 0x4147_4C41;

/// Die Melodie vor und nach der Formung, für das Bild. 0 heißt stimmlos.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Linie {
    /// Sekunden je Eintrag.
    pub schritt_s: f32,
    /// Gesungener Ton (MIDI, gebrochen).
    pub vorher: Vec<f32>,
    /// Der Ton danach.
    pub nachher: Vec<f32>,
    /// Pegel 0…1 gegen den lautesten Rahmen.
    pub pegel: Vec<f32>,
}

/// Ein gesungener Ton in Sekunden ab dem Anfang des Bereichs, seine Höhe als MIDI mit Bruchteil.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Gesungen {
    pub von_s: f64,
    pub bis_s: f64,
    pub ton: f32,
}

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Befund {
    pub grundton: u8,
    pub skala: Skala,
    pub tonart_erkannt: bool,
    pub tiefster_ton: Option<f32>,
    pub hoechster_ton: Option<f32>,
    /// Anteil stimmhafter Zeit 0…1.
    pub stimmhaft: f32,
    pub silben: usize,
    /// Ein [`zug::Zug`] über denselben Sekunden setzt es auf einen anderen Ton.
    pub toene: Vec<Gesungen>,
    /// Der Pegelausgleich gegen das Original.
    pub ausgleich_db: f32,
    pub linie: Linie,
    pub klangbild: klangbild::Klangbild,
}

fn db(x: f32) -> f32 {
    10f32.powf(x / 20.0)
}

/// Eine Stimme, die gemischt wird: Regler, Leiterschritte, Ort, Pegel, Verspätung.
struct Lage {
    werte: Werte,
    versatz: i32,
    ton: f32,
    links: f32,
    rechts: f32,
    spaet: usize,
    saat: u32,
    folge: Folge,
}

#[derive(Clone, Copy, PartialEq)]
enum Folge {
    /// Der Kern stimmt selbst.
    Keine,
    /// Der Melodie nach, auf die Leiter gezogen.
    Melodie,
    /// Akkordton `n` der Tonart, fest.
    Akkord(usize),
    /// Akkordton `n`, ein Akkord je Takt.
    Akkordfolge(usize),
}

type Tonlage = (u8, Skala, bool);

/// Ein gerechnetes Stück: Klang, Melodielinie, Silben (Anfang, Ton, Dauer in Frames) und die einzelnen Töne.
#[derive(Clone, Default)]
struct Teil {
    stereo: Vec<f32>,
    vorher: Vec<f32>,
    nachher: Vec<f32>,
    pegel: Vec<f32>,
    silben: Vec<(i32, f32, f32)>,
    toene: Vec<toene::Ton>,
    bild: [klangbild::Summe; 2],
}

impl Teil {
    fn aus(spur: &Stimmspur, frames: usize, je: usize, fs: f32) -> Self {
        let n = frames / je + 1;
        let rahmen = |i: usize| spur.rahmen.get((i * je) / spur.hop.max(1));
        Self {
            vorher: (0..n)
                .map(|i| match rahmen(i) {
                    Some(r) if r.hz > 0.0 => kern::hz_zu_ton(r.hz),
                    _ => 0.0,
                })
                .collect(),
            pegel: (0..n).map(|i| rahmen(i).map_or(0.0, |r| r.rms)).collect(),
            silben: spur
                .silben
                .iter()
                .map(|s| (s.von, s.ton, (s.bis - s.von).max(0) as f32))
                .collect(),
            toene: toene::finde(spur, fs),
            ..Self::default()
        }
    }

    /// Hängt `von..bis` (Frames der Aufnahme, auf dem Linienraster) an; `teil` beginnt dort bei `ab`.
    fn nimm(&mut self, teil: &Teil, ab: u64, von: u64, bis: u64, je: u64) {
        let (a, b) = (
            (von - ab).div_ceil(je) as usize,
            (bis - ab).div_ceil(je) as usize,
        );
        let stueck = |x: &[f32]| {
            x.get(a.min(x.len())..b.min(x.len()))
                .unwrap_or(&[])
                .to_vec()
        };
        self.vorher.extend(stueck(&teil.vorher));
        self.nachher.extend(stueck(&teil.nachher));
        self.pegel.extend(stueck(&teil.pegel));
        let drin = |frame: i64| (von..bis).contains(&(ab + frame.max(0) as u64));
        self.silben
            .extend(teil.silben.iter().filter(|s| drin(i64::from(s.0))));
        let versetzt = teil.toene.iter().filter(|t| drin(t.von));
        self.toene.extend(versetzt.map(|t| toene::Ton {
            von: t.von + ab as i64,
            bis: t.bis + ab as i64,
            ton: t.ton,
        }));
    }
}

/// Frames je Eintrag der Melodielinie.
fn linienschritt(abtastrate: u32) -> usize {
    (abtastrate as f32 / LINIE_HZ).round().max(1.0) as usize
}

/// Singt ein untersuchtes Stück und legt die Effekte darauf; `spur` trägt seine Marken samt gezogenen Tönen. `tonlage` und
/// `fest` (Pegelausgleich) gelten über Abschnitte hinweg: Der erste mit Gesang legt sie fest, die nächsten übernehmen sie. Der
/// Fortschritt beginnt hinter dem Untersuchen.
fn forme_teil(
    v: &Vorrat,
    spur: &Stimmspur,
    wahl: &Stimmwahl,
    tonlage: &mut Option<Tonlage>,
    fest: &mut Option<f32>,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<Teil, Abgebrochen> {
    let pcm = &v.pcm[..];
    let fs = v.abtastrate as f32;
    let mut teil = v.linie.clone();
    let gesungen =
        teil.vorher.iter().filter(|t| **t > 0.0).count() as f32 > 0.03 * teil.vorher.len() as f32;
    let (grundton, skala, _) = tonlage.unwrap_or_else(|| {
        let (g, s) = tonart(&teil.silben, wahl.grundton, wahl.skala);
        (g, s, true)
    });
    if tonlage.is_none() && gesungen {
        *tonlage = Some((grundton, skala, true));
    }
    let buehne = lagen::Buehne {
        vorrat: v,
        spur,
        wahl,
        grundton,
        skala,
    };
    let lagen::Gesang {
        links: mut l,
        rechts: mut r,
        linie,
    } = lagen::singe(
        &besetzung(wahl, grundton, skala, v.mitte, fs),
        &buehne,
        &mut |p| weiter(0.55 + 0.35 * p),
    )?;

    // Gleich laut wie das Original, sonst gewinnt im Vergleich immer das Lautere.
    let ausgleich = fest.unwrap_or_else(|| lautheitsausgleich(pcm, &l, &r, fs));
    if gesungen {
        *fest = Some(ausgleich);
    }
    let gain = ausgleich * db(wahl.pegel_db);
    for (a, b) in l.iter_mut().zip(r.iter_mut()) {
        *a *= gain;
        *b *= gain;
    }
    if !weiter(0.92) {
        return Err(Abgebrochen);
    }
    if wahl.zischbremse > 0.001 {
        effekte::zischbremse(&mut l, &mut r, fs, wahl.zischbremse);
    }
    if wahl.farbe != Farbe::Klar {
        effekte::farbe(&mut l, &mut r, fs, wahl.farbe);
    }
    if wahl.schnipsel_an() {
        effekte::schnipsel(&mut l, &mut r, fs, wahl, &spur.silben);
    }
    if wahl.sog > 0.001 {
        effekte::sog(&mut l, &mut r, fs, wahl, &spur.silben);
    }
    if wahl.doppler > 0.001 {
        effekte::doppler(&mut l, &mut r, fs, wahl);
    }
    if !weiter(0.97) {
        return Err(Abgebrochen);
    }
    let nass = wahl.mischung;
    let mut aus = Vec::with_capacity(pcm.len());
    for ((f, a), b) in pcm.as_chunks::<2>().0.iter().zip(&l).zip(&r) {
        for (trocken, x) in [(f[0], *a), (f[1], *b)] {
            let y = trocken * (1.0 - nass) + x * nass;
            aus.push(if y.is_finite() { y } else { 0.0 });
        }
    }
    let eingang = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs()));
    effekte::spitzenschutz(&mut aus, fs, eingang.clamp(0.89, 1.0));
    teil.stereo = aus;
    teil.nachher = linie;
    Ok(teil)
}

fn befund_aus(teil: &Teil, schritt_s: f32, abtastrate: u32) -> Befund {
    let laut = teil.pegel.iter().fold(1e-6f32, |m, r| m.max(*r));
    let rund = |x: f32| (x * 100.0).round() / 100.0;
    let sekunde = |frame: i64| (frame as f64 / f64::from(abtastrate) * 1e4).round() / 1e4;
    let mut toene: Vec<f32> = teil.vorher.iter().copied().filter(|t| *t > 0.0).collect();
    toene.sort_by(f32::total_cmp);
    // Die äussersten 2 % sind Ausrutscher der Tonhöhensuche.
    let rand = toene.len() / 50;
    Befund {
        tiefster_ton: toene.get(rand).copied(),
        hoechster_ton: toene.get(toene.len().saturating_sub(1 + rand)).copied(),
        stimmhaft: toene.len() as f32 / teil.vorher.len().max(1) as f32,
        silben: teil.silben.len(),
        toene: (teil.toene.iter())
            .map(|t| Gesungen {
                von_s: sekunde(t.von),
                bis_s: sekunde(t.bis),
                ton: rund(t.ton),
            })
            .collect(),
        linie: Linie {
            schritt_s,
            pegel: teil
                .pegel
                .iter()
                .map(|p| rund((p / laut).min(1.0)))
                .collect(),
            vorher: teil.vorher.iter().map(|t| rund(*t)).collect(),
            nachher: teil.nachher.iter().map(|t| rund(*t)).collect(),
        },
        ..Befund::default()
    }
}

/// Grundton und Skala aus den gesungenen Tönen: Wie viel Zeit liegt auf der Leiter, und wo ruht die Melodie?
fn tonart(silben: &[(i32, f32, f32)], grund: Option<u8>, skala: Option<Skala>) -> (u8, Skala) {
    let mut zeit = [0.0f32; 12];
    let mut letzte = None;
    for (_, ton, dauer) in silben {
        let k = (ton.round() as i32).rem_euclid(12) as usize;
        zeit[k] += dauer;
        letzte = Some(k);
    }
    let summe: f32 = zeit.iter().sum();
    let wahlen: &[Skala] = match &skala {
        Some(s) => std::slice::from_ref(s),
        None => &[Skala::Moll, Skala::Dur],
    };
    let mut best = (f32::MIN, 9u8, wahlen[0]);
    if summe <= 0.0 {
        return (grund.unwrap_or(9), wahlen[0]);
    }
    for g in 0..12u8 {
        if grund.is_some_and(|x| x != g) {
            continue;
        }
        for &s in wahlen {
            let l = kern::leiter(s.nummer());
            let drin = |k: i32| zeit[(i32::from(g) + k).rem_euclid(12) as usize] / summe;
            let auf: f32 = l.iter().map(|k| drin(*k)).sum();
            let terz = l.get(2).map_or(0.0, |k| drin(*k));
            let punkte = auf
                + 0.35 * drin(0)
                + 0.12 * drin(7)
                + 0.12 * terz
                + if letzte == Some(usize::from(g)) {
                    0.12
                } else {
                    0.0
                };
            if punkte > best.0 {
                best = (punkte, g, s);
            }
        }
    }
    (best.1, best.2)
}

fn mittlerer_ton(spur: &Stimmspur) -> f32 {
    let mut t: Vec<f32> = spur
        .marken
        .iter()
        .filter(|m| m.stimme > 0.5)
        .map(|m| m.ton)
        .collect();
    if t.is_empty() {
        return 57.0;
    }
    t.sort_by(f32::total_cmp);
    t[t.len() / 2]
}

/// Grundton in der Lage der Stimme: höchstens sechs Halbtöne neben ihrer Mitte.
fn grund_in_lage(grundton: u8, mitte: f32) -> f32 {
    let g = f32::from(grundton);
    g + ((mitte - g) / 12.0).round() * 12.0
}

/// Wer alles singt.
fn besetzung(wahl: &Stimmwahl, grundton: u8, skala: Skala, mitte: f32, fs: f32) -> Vec<Lage> {
    use kern::*;
    let mut grund = vorgaben();
    grund[TONFANG] = wahl.tonfang;
    // Tonfang 0 heisst: frei, nichts wird gezogen.
    grund[ZIEL] = if wahl.tonfang > 0.001 { 0.0 } else { 3.0 };
    grund[GRUNDTON] = f32::from(grundton);
    grund[TONLEITER] = skala.nummer() as f32;
    grund[TONHOEHE] = wahl.tonhoehe;
    grund[KOPF] = wahl.kehle;
    grund[VIBRATO_ALT] = wahl.vibrato;
    grund[DRIFT] = wahl.vibrato.min(1.0);
    grund[VIBRATO] = wahl.zittern;
    grund[VERDOPPLUNG] = wahl.dopplung;
    grund[STREUUNG] = 0.55;
    grund[RAUHEIT] = wahl.rauheit;
    grund[WAERME] = wahl.waerme;
    grund[HOEHEN] = wahl.hoehen;
    grund[ATEM] = wahl.atem_db;
    grund[ANSTIEG] = 0.001;
    let mut lagen = Vec::new();
    let kunst = if wahl.art == Art::Gesang {
        0.0
    } else {
        wahl.art_anteil
    };
    let (g_sing, g_kunst) = ((1.0 - kunst).sqrt(), kunst.sqrt());
    if g_sing > 0.001 {
        lagen.push(Lage {
            werte: grund,
            versatz: 0,
            ton: 60.0,
            links: g_sing,
            rechts: g_sing,
            spaet: 0,
            saat: SAAT,
            folge: Folge::Keine,
        });
    }
    if g_kunst > 0.001 {
        let lage = grund_in_lage(grundton, mitte + wahl.tonhoehe);
        let mut w = grund;
        w[VERDOPPLUNG] = 0.0;
        match wahl.art {
            Art::Roboter => {
                w[ZIEL] = 2.0;
                w[TONFANG] = 1.0;
                w[VERDOPPLUNG] = wahl.dopplung.max(0.35);
                w[TONHOEHE] = 0.0;
                lagen.push(Lage {
                    werte: w,
                    versatz: 0,
                    ton: lage,
                    links: g_kunst,
                    rechts: g_kunst,
                    spaet: 0,
                    saat: SAAT,
                    folge: Folge::Keine,
                });
            }
            Art::Gesang => {}
            Art::Vocoder | Art::Fluestern => {
                w[ART] = 1.0;
                w[TONHOEHE] = 0.0;
                w[TRAEGER] = if wahl.art == Art::Fluestern {
                    1.0
                } else {
                    0.03
                };
                let akkord = wahl.art == Art::Vocoder && wahl.traeger != wahl::Traeger::Melodie;
                let anzahl = if akkord { 4 } else { 1 };
                for n in 0..anzahl {
                    let mut wn = w;
                    if n > 0 || g_sing > 0.001 {
                        // „S“ und Atem kommen einmal, nicht viermal.
                        wn[ATEM] = -36.0;
                    }
                    let folge = match (akkord, wahl.traeger) {
                        (false, _) => Folge::Melodie,
                        (true, wahl::Traeger::Akkordfolge) => Folge::Akkordfolge(n),
                        _ => Folge::Akkord(n),
                    };
                    // Akkordtöne leicht aufgefächert, der tiefste in der Mitte.
                    let breite = [0.0f32, -0.35, 0.35, 0.0][n];
                    let g = g_kunst / (anzahl as f32).sqrt();
                    lagen.push(Lage {
                        werte: wn,
                        versatz: 0,
                        ton: lage,
                        links: g * (1.0 - breite).min(1.0),
                        rechts: g * (1.0 + breite).min(1.0),
                        spaet: 0,
                        saat: SAAT + 101 * n as u32,
                        folge,
                    });
                }
            }
        }
    }
    // Harmonien singen immer auf der Leiter, auch wenn die Leitstimme frei bleibt.
    const ORTE: [f32; 4] = [-0.55, 0.55, -0.85, 0.85];
    const SPAET_MS: [f32; 4] = [11.0, 17.0, 24.0, 7.0];
    const KEHLE: [f32; 4] = [0.35, -0.4, 0.6, -0.7];
    for (n, h) in wahl.harmonien.iter().enumerate() {
        if h.stufen == 0 {
            continue;
        }
        let mut w = grund;
        w[ZIEL] = 0.0;
        w[TONFANG] = wahl.tonfang.max(0.7);
        w[KOPF] = (wahl.kehle + KEHLE[n]).clamp(-12.0, 12.0);
        w[TONHOEHE] = wahl.tonhoehe + [0.05, -0.06, 0.08, -0.03][n];
        w[ATEM] = (wahl.atem_db - 14.0).max(-36.0);
        // Oktaven bleiben eher in der Mitte, sonst kippt das Bild.
        let ort = ORTE[n] * wahl.breite * if h.stufen % 7 == 0 { 0.4 } else { 1.0 };
        let winkel = (ort + 1.0) * 0.25 * std::f32::consts::PI;
        let g = db(h.pegel_db) * std::f32::consts::SQRT_2;
        lagen.push(Lage {
            werte: w,
            versatz: h.stufen,
            ton: 60.0,
            links: g * winkel.cos(),
            rechts: g * winkel.sin(),
            spaet: (SPAET_MS[n] * 0.001 * fs) as usize,
            saat: SAAT.wrapping_add(7_919 * (n as u32 + 1)),
            folge: Folge::Keine,
        });
    }
    lagen
}

/// Der Ton des Trägers am Frame `p`; `None`, wenn der Kern selbst stimmt. `alt` ist der vorige, wie er ohne Hand klänge: So
/// rasten die Nachbarn eines gezogenen Tons ein wie ohne ihn.
#[allow(clippy::too_many_arguments)]
fn traegerton(
    lage: &Lage,
    spur: &Stimmspur,
    wahl: &Stimmwahl,
    grundton: u8,
    skala: Skala,
    mitte: f32,
    p: usize,
    fs: f32,
    alt: &mut f32,
) -> Option<f32> {
    let akkordton = |stufe: i32, n: usize| {
        let l = kern::mutterleiter(skala.nummer());
        // Grund, Terz, Quinte und der Grundton eine Oktave tiefer.
        let k = stufe + [0, 2, 4, 0][n.min(3)];
        let basis = grund_in_lage(grundton, mitte - 5.0) - if n == 3 { 12.0 } else { 0.0 };
        let mut t = basis + (k.div_euclid(7) * 12 + l[k.rem_euclid(7) as usize]) as f32;
        // Enge Lage: Die Akkorde wechseln, ohne dass der Satz nach oben wegläuft.
        if n < 3 && t > basis + 11.0 {
            t -= 12.0;
        }
        t + wahl.tonhoehe
    };
    let ton = match lage.folge {
        Folge::Keine => return None,
        Folge::Akkord(n) => akkordton(0, n),
        Folge::Akkordfolge(n) => {
            let takt = wahl.takt_bei(p as f32 / fs).floor() as i64;
            let folge: [i32; 4] = if skala == Skala::Dur {
                [0, 4, 5, 3]
            } else {
                [0, 5, 2, 6]
            };
            akkordton(folge[takt.rem_euclid(4) as usize], n)
        }
        Folge::Melodie => {
            let m = spur.marke(p as i32)?;
            if m.stimme <= 0.5 {
                return None;
            }
            let ziel = kern::leiterton(
                skala.nummer(),
                f32::from(grundton),
                m.mitte,
                (*alt - wahl.tonhoehe).max(0.0),
            );
            let h = wahl.tonfang.max(0.5);
            *alt = m.ton + (ziel - m.ton) * h + wahl.tonhoehe;
            return Some(*alt + m.versatz + h * m.hand * (m.mitte - ziel));
        }
    };
    *alt = ton;
    Some(ton)
}

/// Faktor, der die geformte Stimme so laut macht wie das Original (Effektivwert über den lauten Stellen).
fn lautheitsausgleich(pcm: &[f32], l: &[f32], r: &[f32], fs: f32) -> f32 {
    let n = (fs * 0.05) as usize;
    let ein: Vec<f32> = pcm
        .chunks(2 * n.max(1))
        .map(|c| c.iter().map(|x| x * x).sum::<f32>() / c.len() as f32)
        .collect();
    let aus: Vec<f32> = l
        .chunks(n.max(1))
        .zip(r.chunks(n.max(1)))
        .map(|(a, b)| {
            let s: f32 = a.iter().chain(b).map(|x| x * x).sum();
            s / (a.len() + b.len()) as f32
        })
        .collect();
    // Die Schwelle hängt am Lautesten: Pausen und Atem zählen nicht.
    let mittel = |v: &[f32]| {
        let grenze = v.iter().fold(0.0f32, |m, x| m.max(*x)) * 0.01;
        let laut: Vec<f32> = v.iter().copied().filter(|x| *x > grenze).collect();
        if laut.is_empty() {
            0.0
        } else {
            laut.iter().sum::<f32>() / laut.len() as f32
        }
    };
    let (e, a) = (mittel(&ein), mittel(&aus));
    if e <= 1e-12 || a <= 1e-12 {
        1.0
    } else {
        (e / a).sqrt().clamp(0.1, 8.0)
    }
}

#[cfg(test)]
pub(crate) mod tests;
