//! Analyse-Pfad. Der Kern schneidet für seine Zwecke feiner: Ein angeschliffener Einsatz oder der Mitlaut am Tonwechsel wird dort
//! leicht ein eigenes Stück. Hier hängt beides wieder an seiner Silbe; am Klang ändert das nichts.

use super::kern::{Marke, Rahmen, Stimmspur, tiefpass_nullphasig};

/// Was näher beieinander liegt, ist derselbe Ton.
const GLEICH: f32 = 0.7;
/// So tief bricht der Pegel zwischen zwei Silben auf demselben Ton ein, in dB. Echte Grenzen liegen ab 5,0, bloße Schwankung
/// bis 3,7.
const KERBE_DB: f32 = 4.5;
/// Von so weit unten und so lange schleift man einen Ton an.
const SCHLEIFEN: f32 = 3.0;
const SCHLEIFEN_S: f32 = 0.14;
/// Mehr braucht ein Mitlaut am Tonwechsel nicht.
const MITLAUT_S: f32 = 0.13;
/// Ein kürzeres Stück zwischen zwei Tönen ist der Weg dorthin, kein dritter.
const WEG_S: f32 = 0.09;
/// Kürzeres lässt sich weder greifen noch als Ton hören.
const KURZ_S: f32 = 0.045;

/// Ein gesungener Ton in Frames ab dem Anfang des Stücks.
#[derive(Clone, Copy, Debug)]
pub(super) struct Ton {
    pub von: i64,
    pub bis: i64,
    pub ton: f32,
}

/// Ein Stück der Markenliste: `a..b`.
#[derive(Clone, Copy)]
struct Stueck {
    a: usize,
    b: usize,
    ton: f32,
}

/// Der Ton, den ein Stück Gesang trifft: der Median über seine mittleren drei Fünftel.
pub(super) fn mitte(marken: &[Marke]) -> f32 {
    let l = marken.len();
    let mut t: Vec<f32> = marken[l / 5..l - l / 5].iter().map(|m| m.ton).collect();
    t.sort_by(f32::total_cmp);
    t.get(t.len() / 2).copied().unwrap_or(0.0)
}

/// Der Pegel der Rahmen in dB, ohne das Flimmern der einzelnen Perioden.
fn pegel(rahmen: &[Rahmen], je_sekunde: f32) -> Vec<f32> {
    let mut db: Vec<f32> = rahmen
        .iter()
        .map(|r| 20.0 * r.rms.max(1e-6).log10())
        .collect();
    tiefpass_nullphasig(&mut db, 30.0, je_sekunde);
    db
}

/// Wie tief der Pegel an einer Stelle gegen beide Seiten einbricht.
fn kerbe(db: &[f32], ort: usize, je_sekunde: f32) -> f32 {
    let weit = (0.1 * je_sekunde) as usize;
    let nah = (0.03 * je_sekunde) as usize;
    let spitze = |x: &[f32]| x.iter().copied().fold(f32::MIN, f32::max);
    let ort = ort.min(db.len() - 1);
    let links = spitze(&db[ort.saturating_sub(weit)..=ort]);
    let rechts = spitze(&db[ort..(ort + weit + 1).min(db.len())]);
    let tal = db[ort.saturating_sub(nah)..(ort + nah + 1).min(db.len())]
        .iter()
        .copied()
        .fold(f32::MAX, f32::min);
    links.min(rechts) - tal
}

pub(super) fn finde(spur: &Stimmspur, fs: f32) -> Vec<Ton> {
    let marken = &spur.marken;
    if spur.rahmen.is_empty() {
        return Vec::new();
    }
    let hop = spur.hop.max(1);
    let je_sekunde = fs / hop as f32;
    let db = pegel(&spur.rahmen, je_sekunde);
    let mut toene = Vec::new();
    let mut i = 0;
    while i < marken.len() {
        let a = i;
        while i < marken.len() && marken[i].stimme > 0.5 {
            i += 1;
        }
        if i > a {
            strecke(spur, &db, a, i, fs, je_sekunde, &mut toene);
        }
        i += 1;
    }
    toene
}

/// Eine Strecke ohne Pause, `a..b` in der Markenliste.
fn strecke(
    spur: &Stimmspur,
    db: &[f32],
    a: usize,
    b: usize,
    fs: f32,
    je_sekunde: f32,
    toene: &mut Vec<Ton>,
) {
    let marken = &spur.marken;
    // Grenzen des Kerns: Hier wechselt der Ton, oder hier beginnt eine Silbe auf demselben.
    let mut teile: Vec<Stueck> = Vec::new();
    let beginnt = |k: usize| {
        let i = (spur.silben).partition_point(|s| s.einsatz <= marken[k - 1].pos);
        (spur.silben.get(i)).is_some_and(|s| s.einsatz <= marken[k].pos)
    };
    let mut von = a;
    for k in a + 1..=b {
        if k == b || marken[k].mitte != marken[k - 1].mitte || beginnt(k) {
            teile.push(Stueck {
                a: von,
                b: k,
                ton: mitte(&marken[von..k]),
            });
            von = k;
        }
    }
    let dauer = |s: &Stueck| (marken[s.b - 1].pos - marken[s.a].pos) as f32 / fs;
    let bruch = |rechts: &Stueck| {
        kerbe(
            db,
            marken[rechts.a].pos.max(0) as usize / spur.hop.max(1),
            je_sekunde,
        )
    };
    // Eine Grenze nach der anderen fällt, die zwischen den ähnlichsten Tönen zuerst, bis nur noch hörbare übrig sind.
    let faellt = |teile: &[Stueck], k: usize| {
        let (l, r) = (&teile[k - 1], &teile[k]);
        let weit = (l.ton - r.ton).abs();
        let anderer_ton =
            |i: usize, x: &Stueck| (teile.get(i)).is_some_and(|n| (n.ton - x.ton).abs() > GLEICH);
        let mitlaut = dauer(l) < MITLAUT_S && k > 1 && anderer_ton(k - 2, l)
            || dauer(r) < MITLAUT_S && anderer_ton(k + 1, r);
        let angeschliffen = k == 1 && dauer(l) < SCHLEIFEN_S && l.ton < r.ton && weit <= SCHLEIFEN;
        let weg = dauer(l).min(dauer(r)) < WEG_S && weit <= SCHLEIFEN;
        let eins = weg
            || weit <= GLEICH && mitlaut
            || (weit <= GLEICH || angeschliffen) && bruch(r) < KERBE_DB;
        eins.then_some((weit, k))
    };
    while let Some((_, k)) = (1..teile.len())
        .filter_map(|k| faellt(&teile, k))
        .min_by(|x, y| x.0.total_cmp(&y.0))
    {
        let r = teile.remove(k);
        let l = &mut teile[k - 1];
        l.b = r.b;
        l.ton = mitte(&marken[l.a..l.b]);
    }
    toene.extend(teile.iter().filter(|s| dauer(s) >= KURZ_S).map(|s| {
        let letzte = &marken[s.b - 1];
        Ton {
            von: i64::from(marken[s.a].pos),
            bis: i64::from(letzte.pos) + letzte.rechts as i64,
            ton: s.ton,
        }
    }));
}

#[cfg(test)]
mod tests {
    use super::super::kern::Silbe;
    use super::*;

    const HOP: i32 = 240;

    /// Eine gebundene Strecke aus Stücken (Ton, Rahmen, Pegel am Anfang gegen den Rest); jedes beginnt für den Kern eine Silbe.
    fn spur(teile: &[(f32, i32, f32)]) -> Stimmspur {
        let (mut marken, mut silben, mut rahmen) = (Vec::new(), Vec::new(), Vec::new());
        for &(ton, laenge, kerbe) in teile {
            let von = rahmen.len() as i32 * HOP;
            silben.push(Silbe {
                von,
                einsatz: von,
                bis: von + laenge * HOP,
                ton,
                ..Default::default()
            });
            for i in 0..laenge {
                marken.push(Marke {
                    pos: von + i * HOP,
                    links: HOP as f32,
                    rechts: HOP as f32,
                    ton,
                    mitte: ton,
                    stimme: 1.0,
                    ..Default::default()
                });
                rahmen.push(Rahmen {
                    hz: 220.0,
                    aper: 0.0,
                    rms: if i < 6 { 0.1 * kerbe } else { 0.1 },
                });
            }
        }
        Stimmspur {
            frames: rahmen.len() as i32 * HOP,
            pcm: Vec::new(),
            luft: Vec::new(),
            marken,
            silben,
            baender: Vec::new(),
            rahmen,
            hop: HOP as usize,
            pegel: 0.1,
        }
    }

    fn finde_in(teile: &[(f32, i32, f32)]) -> Vec<f32> {
        finde(&spur(teile), 48_000.0)
            .iter()
            .map(|t| t.ton)
            .collect()
    }

    #[test]
    fn jeder_gesungene_ton_steht_einmal_da() {
        // Ein Tonwechsel trennt immer.
        assert_eq!(finde_in(&[(57.0, 60, 1.0), (60.0, 60, 1.0)]), [57.0, 60.0]);
        // Zwei Silben auf demselben Ton trennt nur der Mitlaut dazwischen.
        assert_eq!(finde_in(&[(57.0, 60, 1.0), (57.0, 60, 0.2)]), [57.0, 57.0]);
        assert_eq!(finde_in(&[(57.0, 60, 1.0), (57.2, 60, 1.0)]), [57.2]);
        // Der Mitlaut hinter einem Tonwechsel gehört zu seiner Silbe, auch wenn der Kern dort noch einmal schneidet.
        assert_eq!(
            finde_in(&[(57.0, 60, 1.0), (60.0, 20, 1.0), (60.0, 60, 0.2)]),
            [57.0, 60.0]
        );
        // Von unten angeschliffen ist kein eigener Ton, eine lange Note davor schon.
        assert_eq!(finde_in(&[(55.0, 22, 1.0), (57.0, 80, 1.0)]), [57.0]);
        assert_eq!(finde_in(&[(55.0, 60, 1.0), (57.0, 80, 1.0)]), [55.0, 57.0]);
    }

    #[test]
    fn die_mitte_ueberhoert_anschleifen_und_ausklang() {
        let marke = |ton: f32| Marke {
            ton,
            ..Default::default()
        };
        let m: Vec<Marke> = [50.0, 55.0, 60.1, 60.0, 60.2, 60.1, 60.0, 60.1, 58.0, 52.0]
            .map(marke)
            .to_vec();
        assert_eq!(mitte(&m), 60.1);
        assert_eq!(mitte(&[]), 0.0);
    }
}
