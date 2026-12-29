//! Prüfvektoren von Tantalos: Der Ton schnellt mit dem Anschlag hoch und kommt an, die Saite trägt die Kerben ihrer
//! Zupfstelle, „Halten“ steht auf der Note, die Feder läuft im Takt, gleiche Noten klingen gleich, gebundene gleiten. Alles
//! im Speicher, keine Hördatei.

use super::*;

const FS: f32 = 48_000.0;
const SAITE: GeraeteStimme = GeraeteStimme::TensionString;
type Regler = [f32; GERAET_PARAM_MAX];

/// Die Vorgaben der Tafel mit einzelnen Werten nach Kennung.
fn werte_mit(paare: &[(&str, f32)]) -> Regler {
    let mut w = vorgaben(SAITE);
    for (kennung, wert) in paare {
        let i = param_index(SAITE, kennung).unwrap_or_else(|| panic!("{kennung} fehlt"));
        w[usize::from(i)] = *wert;
    }
    w
}

fn klang(kennung: &str) -> Regler {
    let p = preset(GeraeteArt::StringBass, kennung).unwrap_or_else(|| panic!("{kennung} fehlt"));
    p.werte_fuer("bass").unwrap()
}

fn im_takt(bpm: f64, fs: f32) -> Metallquelle {
    Metallquelle {
        takt: Takt::neu(bpm, f64::from(fs), 0),
        ..Metallquelle::OHNE
    }
}

/// Eine Saite in ihrer Leitung.
struct Saite {
    z: GeraeteZustand,
    leitung: Vec<f32>,
}

impl Saite {
    fn neu(fs: f32) -> Self {
        Self {
            z: GeraeteZustand::neu(SAITE, fs),
            leitung: vec![0.0; LEITUNG_VORAB],
        }
    }

    fn gezupft(fs: f32, bpm: f64, werte: &Regler, note: u8, anschlag: u8) -> Self {
        let mut s = Self::neu(fs);
        s.z.anschlag(note, anschlag, werte, 1, im_takt(bpm, fs));
        s
    }

    fn laufe(&mut self, frames: usize) -> Vec<f32> {
        (0..frames)
            .map(|_| self.z.naechstes_mit(&mut self.leitung))
            .collect()
    }

    fn laufe_stereo(&mut self, frames: usize) -> (Vec<f32>, Vec<f32>) {
        (0..frames)
            .map(|_| self.z.naechstes_stereo_mit(&mut self.leitung))
            .unzip()
    }

    /// Halbtöne des klingenden Tons über der Note.
    fn ueber(&self, note: u8) -> f32 {
        12.0 * (self.z.innen().ton_hz / 440.0).log2() + 69.0 - f32::from(note)
    }
}

fn wurzel(x: &[f32]) -> f64 {
    (x.iter().map(|w| f64::from(*w).powi(2)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Der größte Schritt von einem Frame zum nächsten.
fn sprung(x: &[f32]) -> f32 {
    x.windows(2)
        .map(|p| (p[1] - p[0]).abs())
        .fold(0.0, f32::max)
}

/// Betrag eines Teiltons bei `hz` über das Stück (Goertzel mit Hann-Fenster).
fn teilton(x: &[f32], hz: f64) -> f64 {
    let (mut a, mut b) = (0.0f64, 0.0f64);
    for (n, w) in x.iter().enumerate() {
        let fenster = 0.5 - 0.5 * (core::f64::consts::TAU * n as f64 / x.len() as f64).cos();
        let phase = core::f64::consts::TAU * hz * n as f64 / f64::from(FS);
        a += f64::from(*w) * fenster * phase.cos();
        b += f64::from(*w) * fenster * phase.sin();
    }
    (a * a + b * b).sqrt()
}

/// Der Ton schnellt hoch und ist im Sechzehntel auf seiner Note. Die Vorgabe und „Rollseil“, tiefe Töne, 138 und
/// 145 BPM: am Anriss mindestens drei Halbtöne darüber, nach 70 ms höchstens 0,3 daneben. Kontrolle: Mit
/// einer Tonzeit von 0,3 s und voller Spannung ist er nach 70 ms noch weit oben.
#[test]
fn der_ton_schnellt_hoch_und_kommt_an() {
    let zug = |werte: &Regler, bpm: f64, note: u8, anschlag: u8| {
        let mut s = Saite::gezupft(FS, bpm, werte, note, anschlag);
        s.laufe(96);
        let oben = s.ueber(note);
        s.laufe(3_360 - 96);
        (oben, s.ueber(note))
    };
    for kennung in ["tantalos-gummiseil", "tantalos-rollseil"] {
        let w = klang(kennung);
        for bpm in [138.0, 145.0] {
            for note in [28, 33, 36] {
                for anschlag in [100, 127] {
                    let (oben, unten) = zug(&w, bpm, note, anschlag);
                    assert!(oben > 3.0, "{kennung} {note}/{anschlag}: {oben}");
                    assert!(unten.abs() <= 0.3, "{kennung} {note}/{anschlag}: {unten}");
                }
            }
        }
    }
    let zaeh = werte_mit(&[
        ("tantalos.tensionSemitones", 12.0),
        ("tantalos.relaxSeconds", 0.3),
    ]);
    let (_, lang) = zug(&zaeh, 138.0, 33, 100);
    assert!(lang > 2.0, "{lang}");
}

/// Je härter gezupft, desto weiter zieht die Saite; ohne Spannung und Feder steht der Ton von Anfang an.
#[test]
fn haerter_gezupft_zieht_weiter() {
    let zug = |werte: &Regler, anschlag| {
        let mut s = Saite::gezupft(FS, 138.0, werte, 33, anschlag);
        s.laufe(96);
        s.ueber(33)
    };
    let w = werte_mit(&[("tantalos.spring", 0.0)]);
    let [leise, normal, hart] = [60, 100, 127].map(|a| zug(&w, a));
    assert!(leise > 1.0, "{leise}");
    assert!(
        normal > 1.7 * leise && hart > 1.2 * normal,
        "{leise}, {normal}, {hart}"
    );
    let still = werte_mit(&[("tantalos.spring", 0.0), ("tantalos.tensionSemitones", 0.0)]);
    assert!(zug(&still, 127).abs() < 0.01);
}

/// Der angezeigte Ton ist der klingende: Mit fast geschlossenem Filter bleibt der Grundton, und der Abstand seiner
/// Nulldurchgänge nennt dieselbe Höhe, während der Ton fällt.
#[test]
fn die_anzeige_nennt_den_klingenden_ton() {
    let w = werte_mit(&[
        ("filter.baseHz", 60.0),
        ("filter.resonance", 0.0),
        ("tantalos.driveDb", 0.0),
        ("tantalos.spring", 0.0),
        ("tantalos.relaxSeconds", 0.06),
    ]);
    let mut s = Saite::gezupft(FS, 138.0, &w, 57, 100);
    let mut angezeigt = Vec::new();
    let mut aus = Vec::new();
    for _ in 0..150 {
        aus.extend(s.laufe(32));
        angezeigt.push(s.z.innen().ton_hz);
    }
    let nulldurchgaenge: Vec<f32> = (1..aus.len())
        .filter(|&n| aus[n - 1] < 0.0 && aus[n] >= 0.0)
        .map(|n| n as f32 - aus[n] / (aus[n] - aus[n - 1]))
        .collect();
    let mut geprueft = 0;
    for p in nulldurchgaenge.windows(3).skip(1) {
        // Zwei Perioden um ihre Mitte.
        let hz = 2.0 * FS / (p[2] - p[0]);
        let bei = angezeigt[(p[1] / 32.0) as usize];
        let daneben = 12.0 * (hz / bei).log2();
        assert!(daneben.abs() < 0.3, "bei {}: {daneben}", p[1]);
        geprueft += 1;
    }
    assert!(geprueft > 12, "{geprueft}");
    assert!(angezeigt[2] > 1.2 * angezeigt[149], "der Ton ist gefallen");
}

/// Eine Saite, kein Schwinger mit Tonfahrt: In der Mitte gezupft fehlt der zweite Teilton, bei der Vorgabe ist er da.
#[test]
fn die_zupfstelle_macht_die_kerben() {
    let zweiter = |stelle: f32| {
        let w = werte_mit(&[
            ("tantalos.pluck", stelle),
            ("tantalos.tensionSemitones", 0.0),
            ("tantalos.spring", 0.0),
            ("tantalos.driveDb", 0.0),
            ("filter.baseHz", 12_000.0),
            ("filter.resonance", 0.0),
        ]);
        let x = Saite::gezupft(FS, 138.0, &w, 45, 100).laufe(9_600);
        teilton(&x[960..], 220.0) / teilton(&x[960..], 110.0)
    };
    assert!(zweiter(0.16) > 0.1, "{}", zweiter(0.16));
    assert!(zweiter(0.5) < 0.02, "{}", zweiter(0.5));
}

/// „Halten“ führt nichts zu und lässt nichts weg: Zwischen drei und vier Sekunden bleibt der Ton gleich laut und auf fünf
/// Cent genau auf seiner Note. Losgelassen ist er bald still. Kontrolle: Ohne Halten ist er dann fast weg.
#[test]
fn halten_steht_auf_der_note() {
    let w = |halten| werte_mit(&[("tantalos.sustain", halten), ("tantalos.spring", 0.0)]);
    let mut s = Saite::gezupft(FS, 138.0, &w(0.6), 33, 100);
    let x = s.laufe(4 * 48_000);
    // Fenster von elf ganzen Perioden.
    let (drei, vier) = (wurzel(&x[134_400..144_000]), wurzel(&x[182_400..]));
    assert!(drei > 0.02, "{drei}");
    assert!((20.0 * (vier / drei).log10()).abs() < 0.2, "{drei}, {vier}");
    assert!(s.ueber(33).abs() < 0.05, "{}", s.ueber(33));
    s.z.loslassen();
    s.laufe(24_000);
    assert!(s.z.ruht(), "losgelassen klingt er aus");
    let x = Saite::gezupft(FS, 138.0, &w(0.0), 33, 100).laufe(4 * 48_000);
    assert!(wurzel(&x[182_400..]) < 0.1 * vier);
}

/// Die Feder schwingt im Takt des Stücks und klingt je Umlauf auf 55 % ab; das Filter geht mit. Ein anderes Tempo gilt
/// sofort.
#[test]
fn die_feder_laeuft_im_takt() {
    let w = werte_mit(&[
        ("tantalos.spring", 1.0),
        ("tantalos.springSync", 2.0),
        ("filter.baseHz", 800.0),
        ("tantalos.decaySeconds", 6.0),
    ]);
    // Achtel bei 120 BPM: 12 000 Frames.
    let mut s = Saite::gezupft(FS, 120.0, &w, 33, 100);
    s.laufe(1);
    assert!((s.z.innen().lfo - 1.0).abs() < 1e-3);
    s.laufe(6_000);
    assert!((s.z.innen().lfo + 0.55f32.sqrt()).abs() < 0.01);
    s.laufe(6_000);
    let innen = s.z.innen();
    assert!((innen.lfo - 0.55).abs() < 0.01, "{}", innen.lfo);
    // Voll ausgelenkt drei Oktaven, nach einem Umlauf noch 55 % davon.
    let oktaven = (innen.filter_hz / 800.0).log2();
    assert!((oktaven - 1.65).abs() < 0.04, "{oktaven}");
    // Doppeltes Tempo: Der nächste Umlauf dauert die Hälfte.
    s.z.setze_tempo(Takt::neu(240.0, f64::from(FS), 0));
    s.laufe(6_000);
    assert!((s.z.innen().lfo - 0.55 * 0.55).abs() < 0.01);
}

/// Jede nicht gebundene Note beginnt neu und klingt Bit für Bit wie die vorige, auch in einer benutzten Leitung. Nur wer
/// überlappt, bindet.
#[test]
fn gleiche_noten_klingen_gleich() {
    let w = klang("tantalos-rollseil");
    let mut s = Saite::gezupft(FS, 138.0, &w, 33, 100);
    let erste = s.laufe(5_000);
    assert!(s.z.bindet(true) && !s.z.bindet(false));
    assert!(!s.z.uebernimmt() && s.z.loest_ab());
    s.z.anschlag(33, 100, &w, 99, im_takt(138.0, FS));
    let zweite = s.laufe(5_000);
    assert!(wurzel(&erste) > 0.05);
    assert!(
        erste
            .iter()
            .zip(&zweite)
            .all(|(a, b)| a.to_bits() == b.to_bits())
    );
}

/// Gebunden schwingt die Saite weiter: Der Ton gleitet zur neuen Note, und an der Naht springt nichts weiter als an einem
/// gewöhnlichen Anriss. Unterwegs liegt er immer zwischen beiden Noten; ein neuer Anriss schnellte über sie hinaus.
#[test]
fn gebunden_gleitet_ohne_sprung() {
    let w = werte_mit(&[]);
    for ziel in [28, 36, 45] {
        let mut s = Saite::gezupft(FS, 138.0, &w, 33, 100);
        let vorher = s.laufe(9_600);
        s.z.binde(ziel, 100, &w, 2, im_takt(138.0, FS));
        let mut nachher = vec![vorher[9_599]];
        let weg = 33.0 - f32::from(ziel);
        for ms in 1..=50 {
            nachher.extend(s.laufe(48));
            let ueber = s.ueber(ziel);
            assert!(
                ueber > weg.min(0.0) - 0.3 && ueber < weg.max(0.0) + 0.3,
                "{ziel}: {ueber} Halbtöne nach {ms} ms"
            );
            if ms == 5 {
                assert!((0.4..0.95).contains(&(ueber / weg)), "{ziel}: {ueber}");
            }
        }
        nachher.extend(s.laufe(7_200));
        let (anriss, naht) = (sprung(&vorher[..960]), sprung(&nachher[..960]));
        assert!(naht < 1.6 * anriss, "{ziel}: {naht} gegen {anriss}");
        assert!(s.ueber(ziel).abs() < 0.3, "{ziel}: {}", s.ueber(ziel));
        assert!(
            wurzel(&nachher[..4_800]) > 0.5 * wurzel(&vorher[..4_800]),
            "{ziel}: Jede gebundene Note schlägt voll an"
        );
    }
}

/// Dieselben Werte im klingenden Ton ändern kein Bit; ein anderes Filter wirkt sofort und ohne Knack.
#[test]
fn die_regler_wirken_im_klingenden_ton() {
    let (dunkel, hell) = (
        werte_mit(&[("filter.baseHz", 150.0)]),
        werte_mit(&[("filter.baseHz", 5_000.0)]),
    );
    let lauf = |danach: Option<&Regler>| {
        let mut s = Saite::gezupft(FS, 138.0, &dunkel, 33, 100);
        let mut x = s.laufe(7_213);
        if let Some(w) = danach {
            s.z.setze_werte(w);
        }
        x.extend(s.laufe(7_187));
        x
    };
    let (ohne, gleich, offen) = (lauf(None), lauf(Some(&dunkel)), lauf(Some(&hell)));
    assert!(ohne == gleich);
    assert!(offen[..7_213] == ohne[..7_213] && offen != ohne);
    // Knack hieße: Am Griff springt es weiter als danach im hellen Ton.
    let (griff, danach) = (sprung(&offen[7_200..7_300]), sprung(&offen[7_300..]));
    assert!(griff <= 1.2 * danach, "{griff} gegen {danach}");
}

/// Der Druck hängt an keinem Regler: Der Grundton bleibt auf drei Dezibel gleich, ob der Drive zu oder voll offen ist
/// und ob das Filter tief oder hoch steht. Kontrolle: Der fünfte Teilton geht dabei um mehr als zwölf Dezibel.
#[test]
fn der_grundton_traegt_immer() {
    let pegel = |drive: f32, hz: f32, teil: f64| {
        let w = werte_mit(&[
            ("tantalos.tensionSemitones", 0.0),
            ("tantalos.spring", 0.0),
            ("tantalos.sustain", 1.0),
            ("tantalos.driveDb", drive),
            ("filter.baseHz", hz),
        ]);
        let x = Saite::gezupft(FS, 138.0, &w, 33, 100).laufe(24_000);
        20.0 * teilton(&x[4_800..], 55.0 * teil).log10()
    };
    let lagen = [(0.0, 100.0), (0.0, 4_000.0), (20.0, 100.0), (20.0, 4_000.0)];
    let weite = |teil: f64| {
        let p = lagen.map(|(d, hz)| pegel(d, hz, teil));
        p.iter().fold(f64::MIN, |a, b| a.max(*b)) - p.iter().fold(f64::MAX, |a, b| a.min(*b))
    };
    assert!(weite(1.0) < 3.0, "{}", weite(1.0));
    assert!(weite(5.0) > 12.0, "{}", weite(5.0));
}

/// Breit, und in Mono unverändert: Die Mitte beider Seiten ist bei jeder Breite dieselbe, der Unterschied trägt weder
/// Grundton noch Oktave. Kontrolle: Bei Breite 1 schwingt der dritte Teilton hörbar zwischen den Seiten.
#[test]
fn die_breite_laesst_den_bass_in_der_mitte() {
    let lauf = |breite: f32| {
        let w = werte_mit(&[
            ("tantalos.width", breite),
            ("tantalos.tensionSemitones", 0.0),
            ("tantalos.spring", 0.0),
            ("tantalos.sustain", 1.0),
            ("tantalos.driveDb", 0.0),
            ("filter.baseHz", 1_500.0),
        ]);
        Saite::gezupft(FS, 138.0, &w, 33, 100).laufe_stereo(24_000)
    };
    let ((el, er), (bl, br)) = (lauf(0.0), lauf(1.0));
    assert!(el == er, "ohne Breite sind beide Seiten gleich");
    let mitte: Vec<f32> = bl.iter().zip(&br).map(|(l, r)| 0.5 * (l + r)).collect();
    let daneben = mitte.iter().zip(&el).map(|(a, b)| (a - b).abs());
    assert!(daneben.fold(0.0, f32::max) < 1e-6);
    let seite: Vec<f32> = bl.iter().zip(&br).map(|(l, r)| 0.5 * (l - r)).collect();
    let teil = |k: f64| teilton(&seite[4_800..], 55.0 * k) / teilton(&mitte[4_800..], 55.0);
    assert!(teil(1.0) < 0.02, "{}", teil(1.0));
    assert!(teil(3.0) > 0.05, "{}", teil(3.0));
}

/// Alle Regler am Anschlag, tief und hoch, hart gezupft und mitten im Ton umgestellt: endlich und begrenzt.
#[test]
fn an_allen_reglerenden_bleibt_es_ruhig() {
    let enden: Vec<(usize, [f32; 2])> = tafel(SAITE)
        .iter()
        .enumerate()
        .filter(|(_, p)| p.kennung != "tantalos.springSync" && p.kennung != "tantalos.pluck")
        .map(|(i, p)| (i, [p.min as f32, p.max as f32]))
        .collect();
    assert_eq!(enden.len(), 9);
    for ecke in 0..512usize {
        let stelle = |ecke: usize| {
            let mut w = vorgaben(SAITE);
            for (bit, (platz, werte)) in enden.iter().enumerate() {
                w[*platz] = werte[(ecke >> bit) & 1];
            }
            w[1] = [0.05, 0.5][ecke & 1];
            w
        };
        let note = [24, 72][(ecke >> 3) & 1];
        let mut s = Saite::gezupft(FS, 138.0, &stelle(ecke), note, 127);
        let (mut x, r) = s.laufe_stereo(2_400);
        x.extend(r);
        s.z.setze_werte(&stelle(511 - ecke));
        let (l, r) = s.laufe_stereo(2_400);
        x.extend(l.into_iter().chain(r));
        let spitze = x.iter().fold(0.0f32, |a, w| a.max(w.abs()));
        assert!(x.iter().all(|w| w.is_finite()), "Ecke {ecke}");
        assert!(spitze < 2.5, "Ecke {ecke}: {spitze}");
    }
}

/// Auch die höchsten Noten klingen, und keine knallt: Was über der halben Abtastrate läge, schwingt nicht mit.
#[test]
fn die_hoechsten_noten_klingen_und_keine_knallt() {
    let voll = |platz: &str| {
        tafel(SAITE)
            .iter()
            .find(|p| p.kennung == platz)
            .map(|p| p.max as f32)
            .unwrap()
    };
    let gespannt = werte_mit(&[(
        "tantalos.tensionSemitones",
        voll("tantalos.tensionSemitones"),
    )]);
    for fs in [44_100.0f32, 48_000.0, 96_000.0] {
        for note in [84u8, 96, 100, 104, 106, 107, 108, 112, 120, 127] {
            for werte in [&werte_mit(&[]), &gespannt] {
                let mut s = Saite::gezupft(fs, 138.0, werte, note, 127);
                let x = s.laufe((0.06 * fs) as usize);
                let spitze = x.iter().fold(0.0f32, |a, w| a.max(w.abs()));
                assert!(spitze < 1.5, "{fs} Hz, Note {note}: Spitze {spitze}");
                let grundton = 440.0 * ((f32::from(note) - 69.0) / 12.0).exp2();
                let hinten = wurzel(&x[x.len() * 3 / 4..]);
                assert!(
                    grundton > 0.25 * fs || hinten > 1e-5,
                    "{fs} Hz, Note {note}: verstummt"
                );
            }
        }
    }
}

/// Bei jeder Rate derselbe Klang: gleich laut auf 0,3 dB, der Ton auf fünf Cent gleich.
#[test]
fn die_rate_aendert_den_klang_nicht() {
    let messe = |fs: f32| {
        let mut s = Saite::gezupft(fs, 138.0, &werte_mit(&[]), 33, 100);
        let x = s.laufe((0.07 * fs) as usize);
        let ton = s.ueber(33);
        (20.0 * wurzel(&x).log10(), ton)
    };
    let (laut, ton) = messe(48_000.0);
    for fs in [44_100.0, 96_000.0] {
        let (l, t) = messe(fs);
        assert!((l - laut).abs() < 0.3, "{fs}: {l} statt {laut}");
        assert!((t - ton).abs() < 0.05, "{fs}: {t} statt {ton}");
    }
}

/// Ohne Leitung schweigt die Saite und gibt ihren Platz frei.
#[test]
fn ohne_leitung_schweigt_sie() {
    let mut z = GeraeteZustand::neu(SAITE, FS);
    z.anschlag(33, 100, &werte_mit(&[]), 1, Metallquelle::OHNE);
    assert!(!z.ruht());
    assert_eq!(z.naechstes_mit(&mut []), 0.0);
    assert!(z.ruht());
}
