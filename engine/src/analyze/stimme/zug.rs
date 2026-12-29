//! Einzelne gesungene Töne von Hand setzen.
//!
//! Analyse-Pfad. Ein Zug nennt ein Stück Zeit der Aufnahme und einen Abstand in Halbtönen, nie die Nummer einer Silbe:
//! Hörprobe und ganzer Clip untersuchen verschieden lange Stücke und zählen verschieden.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use super::kern::{Marke, Stimmspur};
use super::toene;

/// So viele gezogene Töne trägt eine Einstellung.
const ZUEGE_MAX: usize = 512;
const HALBTOENE_MAX: f32 = 24.0;
/// Hängen zwei Töne ohne Pause aneinander, gleitet die Stimme so lange vor und nach der Grenze: So schnell kommt eine Kehle von
/// Ton zu Ton.
const GLEITEN_S: f64 = 0.035;
/// Beginnt oder endet eine gesungene Strecke so knapp neben dem Zug, gehört sie ganz dazu: Zwei Untersuchungen derselben Stelle
/// finden ihren Rand nicht auf die Millisekunde gleich.
const RAND_S: f64 = 0.04;
/// So viele Perioden hat die Stimme hinter einem gezogenen Ton, um auf die Marken der Aufnahme zurückzufinden ([`Marke::einholen`]).
const EINHOLEN: usize = 24;

/// Ein Stück Gesang, das auf einem anderen Ton klingen soll.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct Zug {
    pub von_s: f64,
    pub bis_s: f64,
    /// Halbtöne über (+) oder unter (−) dem gesungenen Ton.
    pub toene: f32,
}

impl Zug {
    /// Wie viel davon in `von..bis` liegt, in Sekunden.
    fn deckt(&self, von: f64, bis: f64) -> f64 {
        self.bis_s.min(bis) - self.von_s.max(von)
    }
}

/// Nach der Zeit geordnet, jeder brauchbar, keine zwei zugleich: Wo sie sich überlappen, gilt der spätere.
pub(super) fn sauber(zuege: &[Zug]) -> Vec<Zug> {
    let brauchbar =
        |z: &Zug| z.bis_s > z.von_s && (z.bis_s - z.von_s).is_finite() && z.toene.is_finite();
    let mut z: Vec<Zug> = zuege
        .iter()
        .filter(|z| brauchbar(z))
        .map(|z| Zug {
            toene: z.toene.clamp(-HALBTOENE_MAX, HALBTOENE_MAX),
            ..*z
        })
        .collect();
    z.sort_by(|a, b| a.von_s.total_cmp(&b.von_s));
    z.truncate(ZUEGE_MAX);
    for i in 1..z.len() {
        z[i - 1].bis_s = z[i - 1].bis_s.min(z[i].von_s);
    }
    z.retain(|z| z.bis_s > z.von_s);
    z
}

/// Die Stimmspur mit den gezogenen Tönen (Sekunden ab ihrem ersten Frame); ohne einen Zug darin dieselbe.
pub(super) fn gezogen<'a>(spur: &'a Stimmspur, zuege: &[Zug], fs: f32) -> Cow<'a, Stimmspur> {
    let dauer = f64::from(spur.frames) / f64::from(fs);
    if !zuege.iter().any(|z| z.deckt(0.0, dauer) > 0.0) {
        return Cow::Borrowed(spur);
    }
    let mut neu = spur.clone();
    lege(&mut neu.marken, zuege, fs);
    Cow::Owned(neu)
}

/// Schreibt die Züge auf die Marken.
pub(super) fn lege(marken: &mut [Marke], zuege: &[Zug], fs: f32) {
    if zuege.is_empty() {
        return;
    }
    let mut i = 0;
    while i < marken.len() {
        let a = i;
        while i < marken.len() && marken[i].stimme > 0.5 {
            i += 1;
        }
        if i > a {
            strecke(&mut marken[a..i], zuege, f64::from(fs));
        }
        i += 1;
    }
}

/// Eine gesungene Strecke ohne Pause.
fn strecke(marken: &mut [Marke], zuege: &[Zug], fs: f64) {
    let zeit: Vec<f64> = marken
        .iter()
        .map(|m| (f64::from(m.pos) + f64::from(m.bruch)) / fs)
        .collect();
    let (erste, letzte) = (zeit[0], zeit[zeit.len() - 1]);
    let genug = RAND_S.min(0.5 * (letzte - erste));
    let hier: Vec<Zug> = zuege
        .iter()
        .filter(|z| z.deckt(erste, letzte) > genug)
        .copied()
        .collect();
    if hier.is_empty() {
        return;
    }
    let gilt = |t: f64| {
        hier.iter().position(|z| {
            (t >= z.von_s || z.von_s < erste + RAND_S) && (t < z.bis_s || z.bis_s > letzte - RAND_S)
        })
    };
    let nummer: Vec<Option<usize>> = zeit.iter().map(|t| gilt(*t)).collect();
    let mut hart = vec![(0.0f32, 0.0f32); marken.len()];
    let mut i = 0;
    while i < marken.len() {
        let a = i;
        while i < marken.len() && nummer[i] == nummer[a] {
            i += 1;
        }
        let Some(z) = nummer[a].and_then(|n| hier.get(n)) else {
            continue;
        };
        // Der ganze Zug hat eine Mitte, auch wenn die Untersuchung ihn in zwei Noten teilt: Sie liegt danach auf dem neuen Ton.
        let mitte = toene::mitte(&marken[a..i]);
        for (m, h) in marken[a..i].iter_mut().zip(&mut hart[a..i]) {
            m.drift += m.mitte - mitte;
            m.mitte = mitte;
            *h = (z.toene, 1.0);
        }
    }
    let mut zurueck = 0;
    for (i, m) in marken.iter_mut().enumerate() {
        let nah = |j: &usize| (zeit[*j] - zeit[i]).abs() < GLEITEN_S;
        let von = (0..i).rev().take_while(nah).last().unwrap_or(i);
        let bis = (i..zeit.len()).take_while(nah).last().unwrap_or(i);
        (m.versatz, m.hand) = hart[i];
        if hart[von..=bis].iter().any(|h| *h != hart[i]) {
            // Eine Glocke über die Nachbarn: genau auf der Grenze die Mitte zwischen beiden Tönen.
            let (mut summe, mut versatz, mut hand) = (0.0f32, 0.0f32, 0.0f32);
            for j in von..=bis {
                let d = (zeit[j] - zeit[i]) / GLEITEN_S;
                let breite = zeit[(j + 1).min(bis)] - zeit[j.saturating_sub(1).max(von)];
                let g = ((1.0 + (std::f64::consts::PI * d).cos()) * breite) as f32;
                summe += g;
                versatz += g * hart[j].0;
                hand += g * hart[j].1;
            }
            if summe > 0.0 {
                (m.versatz, m.hand) = (versatz / summe, hand / summe);
            }
        }
        zurueck = if m.hand > 0.0 {
            EINHOLEN
        } else {
            zurueck.saturating_sub(1)
        };
        m.einholen = zurueck > 0;
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::kunststimme;
    use super::super::{Abgebrochen, Art, Skala, Stimmwahl, Vorrat};
    use super::super::{besetzung, forme_lang, lagen, linienschritt};
    use super::*;

    const FS: u32 = 48_000;

    fn vorrat(pcm: Vec<f32>) -> Vorrat {
        Vorrat::neu(pcm, FS, &mut |_| true).unwrap()
    }

    fn drei_silben() -> Vec<f32> {
        kunststimme(&[(57.0, 0.7), (60.0, 0.7), (64.0, 0.7)], 30.0)
    }

    fn singe(v: &Vorrat, wahl: &Stimmwahl) -> Vec<f32> {
        v.singe(wahl, &mut |_| true).unwrap().0
    }

    /// Welche Töne in einer Aufnahme stehen.
    fn hoere(pcm: Vec<f32>) -> Vec<toene::Ton> {
        vorrat(pcm).linie.toene
    }

    /// Ein Zug über genau diesem Ton.
    fn auf(t: &toene::Ton, halbtoene: f32) -> Zug {
        let s = |frame: i64| frame as f64 / f64::from(FS);
        Zug {
            von_s: s(t.von),
            bis_s: s(t.bis),
            toene: halbtoene,
        }
    }

    fn in_a_moll() -> Stimmwahl {
        Stimmwahl {
            grundton: Some(9),
            skala: Some(Skala::Moll),
            ..Default::default()
        }
    }

    fn bits(x: &[f32]) -> Vec<u32> {
        x.iter().map(|v| v.to_bits()).collect()
    }

    /// Drei Silben, die mittlere wandert: Sie trifft auf zehn Cent, die Nachbarn bleiben auf fünf. Auch zwischen den Tönen der
    /// Leiter bleibt sie, wo die Hand sie hingesetzt hat, wenn der Tonfang die übrigen holt.
    #[test]
    fn eine_gezogene_silbe_trifft_und_laesst_die_nachbarn_stehen() {
        let v = vorrat(drei_silben());
        let silben = v.linie.toene.clone();
        assert_eq!(silben.len(), 3, "{silben:?}");
        for (tonfang, ziel) in [(0.0, 64.0), (1.0, 64.0), (1.0, 61.5)] {
            let mut wahl = Stimmwahl {
                tonfang,
                ..in_a_moll()
            };
            let ohne = hoere(singe(&v, &wahl));
            wahl.zuege = vec![auf(&silben[1], ziel - silben[1].ton)];
            let mit = hoere(singe(&v, &wahl));
            assert_eq!((ohne.len(), mit.len()), (3, 3));
            assert!((mit[1].ton - ziel).abs() < 0.1, "{ziel}: {}", mit[1].ton);
            for i in [0, 2] {
                let weg = (mit[i].ton - ohne[i].ton).abs();
                assert!(weg < 0.05, "{tonfang}: Nachbar {i} um {weg}");
            }
        }
    }

    /// Die Harmonie geht mit und bleibt in der Leiter: Über C liegt E, über dem gezogenen E liegt G.
    #[test]
    fn die_terz_geht_mit_und_bleibt_in_der_leiter() {
        let v = vorrat(drei_silben());
        let silbe = v.linie.toene[1];
        let mut wahl = in_a_moll();
        wahl.harmonien[0].stufen = 2;
        let mut terz = |zuege: Vec<Zug>| {
            wahl.zuege = zuege;
            let spur = gezogen(&v.spur, &wahl.zuege, FS as f32);
            let alle = besetzung(&wahl, 9, Skala::Moll, v.mitte, FS as f32);
            let buehne = lagen::Buehne {
                vorrat: &v,
                spur: &spur,
                wahl: &wahl,
                grundton: 9,
                skala: Skala::Moll,
            };
            let gesang = lagen::singe_mit(&alle[1..], &buehne, 1, 1 << 20, &mut |_| true).unwrap();
            gesang.linie[mitten_in(&silbe)]
        };
        assert!((terz(Vec::new()) - 64.0).abs() < 0.1);
        assert!((terz(vec![auf(&silbe, 64.0 - silbe.ton)]) - 67.0).abs() < 0.1);
    }

    /// Der Eintrag der Melodielinie in der Mitte eines Tons.
    fn mitten_in(t: &toene::Ton) -> usize {
        (t.von + t.bis) as usize / 2 / linienschritt(FS)
    }

    /// Auch der Vocoder singt die gezogene Melodie, und seine Nachbartöne rasten ein wie ohne den Zug.
    #[test]
    fn der_vocoder_folgt_der_hand() {
        let v = vorrat(drei_silben());
        let silben = v.linie.toene.clone();
        for tonfang in [0.0, 1.0] {
            let mut wahl = Stimmwahl {
                tonfang,
                art: Art::Vocoder,
                ..in_a_moll()
            };
            let mut linie = |zuege: Vec<Zug>| {
                wahl.zuege = zuege;
                let linie = v.singe(&wahl, &mut |_| true).unwrap().1.linie.nachher;
                silben
                    .iter()
                    .map(|t| linie[mitten_in(t)])
                    .collect::<Vec<_>>()
            };
            let ohne = linie(Vec::new());
            let mit = linie(vec![auf(&silben[1], 61.5 - silben[1].ton)]);
            assert_eq!((mit[0], mit[2]), (ohne[0], ohne[2]));
            // Bis hundert Prozent bleibt ein Rest Vibrato stehen.
            assert!(
                (mit[1] - 61.5).abs() < 0.2,
                "{tonfang}: {mit:?} statt {ohne:?}"
            );
        }
    }

    /// Ohne Zug und mit einem außerhalb des Stücks klingt es Bit für Bit gleich; Hörprobe und lange Rechnung ziehen dasselbe.
    #[test]
    fn hoerprobe_und_datei_ziehen_gleich_und_ohne_zug_aendert_sich_nichts() {
        let pcm = drei_silben();
        let v = vorrat(pcm.clone());
        let mut wahl = Stimmwahl {
            dopplung: 0.4,
            ..in_a_moll()
        };
        let ohne = singe(&v, &wahl);
        wahl.zuege = vec![Zug {
            von_s: 50.0,
            bis_s: 51.0,
            toene: 5.0,
        }];
        assert!(bits(&singe(&v, &wahl)) == bits(&ohne));
        wahl.zuege.push(auf(&v.linie.toene[1], -3.0));
        let kurz = singe(&v, &wahl);
        assert!(bits(&kurz) != bits(&ohne));
        let mut lang = Vec::new();
        forme_lang::<Abgebrochen>(
            (pcm.len() / 2) as u64,
            FS,
            60 * u64::from(FS),
            &wahl,
            &mut |von, n| Ok(pcm[2 * von as usize..2 * (von + n) as usize].to_vec()),
            Some(&mut |x: &[f32]| {
                lang.extend_from_slice(x);
                Ok(())
            }),
            &mut |_| true,
        )
        .unwrap();
        assert!(bits(&kurz) == bits(&lang));
    }

    /// In einer langen Aufnahme zählen Töne und Züge ab ihrem Anfang, nicht ab dem des Abschnitts.
    #[test]
    fn ein_zug_trifft_auch_im_dritten_abschnitt() {
        let zeile = [57.0, 60.0, 64.0, 62.0, 57.0].map(|ton| (ton, 0.7));
        let mut pcm = Vec::new();
        for _ in 0..4 {
            pcm.extend(kunststimme(&zeile, 0.0));
            pcm.extend(std::iter::repeat_n(0.0f32, FS as usize));
        }
        let mut abschnitte = 0;
        let mut forme = |wahl: &Stimmwahl, pcm: &[f32]| {
            let mut aus = Vec::new();
            abschnitte = 0;
            let b = forme_lang::<Abgebrochen>(
                (pcm.len() / 2) as u64,
                FS,
                15 * u64::from(FS),
                wahl,
                &mut |von, n| {
                    abschnitte += 1;
                    Ok(pcm[2 * von as usize..2 * (von + n) as usize].to_vec())
                },
                Some(&mut |x: &[f32]| {
                    aus.extend_from_slice(x);
                    Ok(())
                }),
                &mut |_| true,
            )
            .unwrap();
            (aus, b.toene)
        };
        // Je Zeile fünf Silben zu 0,7 s und eine halbe Sekunde Stille, vor jedem Vokal 80 ms Zischlaut: die dritte der vierten.
        let (nr, von_s) = (17, 3.0 * 4.0 + 2.0 * 0.7 + 0.08);
        let mut wahl = in_a_moll();
        wahl.zuege = vec![Zug {
            von_s,
            bis_s: von_s + 0.6,
            toene: 4.0,
        }];
        let (aus, vorher) = forme(&wahl, &pcm);
        assert_eq!(vorher.len(), 20);
        assert!((vorher[nr].von_s - von_s).abs() < 0.03, "{:?}", vorher[nr]);
        let (_, nachher) = forme(&in_a_moll(), &aus);
        assert!(abschnitte >= 3, "nur {abschnitte} Abschnitte");
        assert_eq!(nachher.len(), 20);
        for (i, (a, b)) in vorher.iter().zip(&nachher).enumerate() {
            let soll = if i == nr { 4.0 } else { 0.0 };
            assert!((b.ton - a.ton - soll).abs() < 0.12, "Ton {i}: {a:?} {b:?}");
        }
    }

    /// Eine gebundene Zeile, eine Marke je fünf Millisekunden: Um die Grenzen gleitet es, daneben steht alles.
    #[test]
    fn gebundene_toene_gleiten_statt_zu_springen() {
        let marke = |i: i32| Marke {
            pos: i * 240,
            links: 240.0,
            rechts: 240.0,
            ton: 57.0,
            mitte: 57.0,
            stimme: 1.0,
            ..Default::default()
        };
        let mut marken: Vec<Marke> = (0..200).map(marke).collect();
        let zug = Zug {
            von_s: 0.4,
            bis_s: 0.7,
            toene: 6.0,
        };
        lege(&mut marken, &[zug], FS as f32);
        let v: Vec<f32> = marken.iter().map(|m| m.versatz).collect();
        assert!(v[..73].iter().chain(&v[147..]).all(|x| *x == 0.0));
        assert!(v[88..132].iter().all(|x| (x - 6.0).abs() < 1e-3));
        assert!((v[80] - 3.0).abs() < 0.5 && (v[140] - 3.0).abs() < 0.5);
        assert!(
            v[72..89]
                .windows(2)
                .all(|w| (-1e-4..1.0).contains(&(w[1] - w[0])))
        );
        // Danach hat die Stimme zwei Dutzend Perioden Zeit, auf ihre Marken zurückzufinden.
        assert!(marken[150].einholen && !marken[199].einholen && !marken[60].einholen);
        assert!(marken.iter().all(|m| m.ton == 57.0));
    }

    #[test]
    fn unbrauchbare_zuege_fallen_heraus_und_ueberlappen_sich_nicht() {
        let z = |von_s: f64, bis_s: f64, toene: f32| Zug {
            von_s,
            bis_s,
            toene,
        };
        let da = sauber(&[
            z(3.0, 4.0, 99.0),
            z(1.0, 2.5, 2.0),
            z(2.0, 3.0, 0.0),
            z(5.0, 5.0, 1.0),
            z(f64::NAN, 7.0, 1.0),
            z(6.0, 7.0, f32::NAN),
        ]);
        assert_eq!(da, [z(1.0, 2.0, 2.0), z(2.0, 3.0, 0.0), z(3.0, 4.0, 24.0)]);
        let viele: Vec<Zug> = (0..700)
            .map(|i| z(f64::from(i), f64::from(i) + 0.5, 1.0))
            .collect();
        assert_eq!(sauber(&viele).len(), ZUEGE_MAX);
    }

    /// Am Text der Wahl hängt der Dateiname, und ein älteres Paket kennt das Feld nicht: Ohne Züge steht es nicht da.
    #[test]
    fn eine_wahl_ohne_zuege_nennt_keine() {
        let mut wahl = Stimmwahl::default();
        assert!(!serde_json::to_string(&wahl).unwrap().contains("zuege"));
        wahl.zuege = vec![Zug {
            von_s: 1.25,
            bis_s: 1.75,
            toene: -2.5,
        }];
        let text = serde_json::to_string(&wahl).unwrap();
        let ende = r#""zuege":[{"vonS":1.25,"bisS":1.75,"toene":-2.5}]}"#;
        assert!(text.ends_with(ende), "{text}");
        assert_eq!(serde_json::from_str::<Stimmwahl>(&text).unwrap(), wahl);
        assert_eq!(wahl.ab(1.0).zuege[0].von_s, 0.25);
        assert!(serde_json::from_str::<Stimmwahl>(r#"{"zuege":[{"silbe":3}]}"#).is_err());
    }
}
