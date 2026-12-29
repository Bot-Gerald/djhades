//! Quellentrennung ohne Modell: harmonisch gegen perkussiv.
//!
//! Analyse-Pfad. Offline, nie im Callback. Eine reine Funktion: Sie bekommt
//! Samples und gibt Samples zurück; nichts hier öffnet eine Datei, nimmt ein
//! Schloss oder startet einen Thread.
//!
//! ## Das Verfahren in fünf Zeilen (Fitzgerald 2010)
//!
//! Dieselbe Kurzzeit-Fourier wie in [`super::spektrum`] — Fenster 2048, Hop 512,
//! periodisches Hann.

use super::fft::fft;
use super::spektrum::{BINS, FENSTER, HOP, fenster};

/// Wie viele Rahmen der Medianfilter über die Zeit sieht.
///
/// Ungerade, damit der Median ein vorhandener Wert ist und kein
/// Mittelwert zweier Nachbarn. 17 Rahmen sind bei 44,1 kHz 197 ms: lang
/// genug, dass ein einzelner Anschlag (der über rund vier Rahmen streut)
/// den Median nicht bewegt, und kurz genug, dass ein zwei Sekunden langer
/// Ton als gehalten gilt.
pub const MEDIAN_ZEIT_RAHMEN: usize = 17;

/// Wie viele Bins der Medianfilter über die Frequenz sieht.
///
/// Ebenfalls ungerade und ebenfalls 17 — bei 44,1 kHz sind das 366 Hz. Ein Sinus
/// belegt zwei bis drei Bins; sein Median über 17 Bins ist deshalb der Grundpegel
/// daneben und nicht er selbst.
pub const MEDIAN_FREQ_BINS: usize = 17;

/// Mit welcher Potenz die beiden Schätzungen gegeneinander stehen.
///
/// Zwei ist der Wiener-Fall: Die Maske ist das Verhältnis der Leistungen.
/// Eins wäre weicher, „unendlich" die harte Entscheidung für eine Seite.
const MASKE_POTENZ: i32 = 2;

/// Wie viele Rahmen zwischen zwei Blicken auf den Abbruch liegen.
const ABBRUCH_ALLE: usize = 64;

/// Die beiden Stems, verschachtelt wie die Quelle.
#[derive(Debug, Clone, PartialEq)]
pub struct Stems {
    pub harmonisch: Vec<f32>,
    pub perkussiv: Vec<f32>,
    pub kanaele: usize,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trennfehler {
    Abgebrochen,
    /// Die Puffer passen nicht in den Speicher, den der Haushalt erlaubt.
    KeinSpeicher {
        bytes: u64,
    },
    /// Kanalzahl oder Länge ergeben keine rechenbare Aufgabe.
    LeereQuelle,
}

/// Trennt `pcm` in einen harmonischen und einen perkussiven Anteil.
///
/// `pcm` ist verschachtelt (`kanaele` Werte je Frame). Jeder Kanal bekommt seine
/// eigenen Masken — anders als bei der spektralen Dämpfung, wo eine gemeinsame
/// Maske einen Störton in der Mitte hält.
pub fn trenne(
    pcm: &[f32],
    kanaele: usize,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Stems, Trennfehler> {
    if kanaele == 0 || pcm.is_empty() || !pcm.len().is_multiple_of(kanaele) {
        return Err(Trennfehler::LeereQuelle);
    }
    let frames = pcm.len() / kanaele;
    let rahmen = rahmenzahl(frames);
    let mut harmonisch = belegen(pcm.len())?;
    let mut perkussiv = belegen(pcm.len())?;
    let mut betraege: Vec<f32> = Vec::new();
    betraege
        .try_reserve_exact(rahmen * BINS)
        .map_err(|_| Trennfehler::KeinSpeicher {
            bytes: (rahmen * BINS * 4) as u64,
        })?;
    betraege.resize(rahmen * BINS, 0.0);

    let w = fenster(FENSTER);
    for nummer in 0..kanaele {
        let kanal = Kanal {
            pcm,
            kanaele,
            nummer,
            w: &w,
        };
        betraege_rechnen(&kanal, &mut betraege, soll_abbrechen)?;
        masken_anwenden(
            &kanal,
            &betraege,
            &mut harmonisch,
            &mut perkussiv,
            soll_abbrechen,
        )?;
    }
    Ok(Stems {
        harmonisch,
        perkussiv,
        kanaele,
    })
}

/// Ein Nullpuffer der verlangten Länge, oder ein ehrlicher Fehler.
fn belegen(laenge: usize) -> Result<Vec<f32>, Trennfehler> {
    let mut puffer: Vec<f32> = Vec::new();
    puffer
        .try_reserve_exact(laenge)
        .map_err(|_| Trennfehler::KeinSpeicher {
            bytes: (laenge * 4) as u64,
        })?;
    puffer.resize(laenge, 0.0);
    Ok(puffer)
}

/// Wie viele Rahmen über ein Signal dieser Länge liegen.
///
/// Der Vorlauf ist ein volles Fenster — dieselbe Rechnung wie in
/// [`super::spektrum`]: Damit liegen über dem ersten echten Sample genauso
/// viele Rahmen wie über jedem anderen.
fn rahmenzahl(frames: usize) -> usize {
    (FENSTER + frames + FENSTER).div_ceil(HOP)
}

/// Wo Rahmen `j` im echten Signal beginnt (negativ im Vorlauf).
fn rahmenstart(j: usize) -> isize {
    j as isize * HOP as isize - FENSTER as isize
}

/// Ein Kanal der Quelle samt seinem Analysefenster.
///
/// Als eigener Wert und nicht als vier Argumente: `kanaele` und
/// `nummer` sind beides Zahlen ohne Einheit, und eine vertauschte
/// Reihenfolge fiele an der Aufrufstelle niemandem auf.
struct Kanal<'a> {
    pcm: &'a [f32],
    kanaele: usize,
    nummer: usize,
    w: &'a [f64],
}

impl Kanal<'_> {
    fn frames(&self) -> usize {
        self.pcm.len() / self.kanaele
    }

    /// Liest einen gefensterten Rahmen. Ausserhalb des Signals liegt Stille.
    fn rahmen_lesen(&self, start: isize, re: &mut [f64], im: &mut [f64]) {
        let frames = self.frames();
        for (k, ((r, i), fensterwert)) in re
            .iter_mut()
            .zip(im.iter_mut())
            .zip(self.w.iter())
            .enumerate()
        {
            let index = start + k as isize;
            let wert = if index >= 0 && (index as usize) < frames {
                f64::from(self.pcm[index as usize * self.kanaele + self.nummer])
            } else {
                0.0
            };
            *r = wert * fensterwert;
            *i = 0.0;
        }
    }
}

/// Füllt die Betragsmatrix eines Kanals: `rahmen × BINS`.
fn betraege_rechnen(
    kanal: &Kanal<'_>,
    betraege: &mut [f32],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), Trennfehler> {
    let mut re = vec![0.0f64; FENSTER];
    let mut im = vec![0.0f64; FENSTER];
    for j in 0..rahmenzahl(kanal.frames()) {
        if j % ABBRUCH_ALLE == 0 && soll_abbrechen() {
            return Err(Trennfehler::Abgebrochen);
        }
        kanal.rahmen_lesen(rahmenstart(j), &mut re, &mut im);
        fft(&mut re, &mut im);
        let zeile = &mut betraege[j * BINS..(j + 1) * BINS];
        for (k, wert) in zeile.iter_mut().enumerate() {
            *wert = re[k].hypot(im[k]) as f32;
        }
    }
    Ok(())
}

/// Zweiter Durchgang: Masken bilden, anwenden, zurücktransformieren.
///
/// Die Fourier wird neu gerechnet und nicht aufgehoben. Ein
/// gespeichertes komplexes Spektrum wäre bei 60 Sekunden 92 MiB je Kanal;
/// die zweite Transformation kostet Rechenzeit, die der Haushalt hat, und
/// keinen Speicher, den er nicht hat.
fn masken_anwenden(
    kanal: &Kanal<'_>,
    betraege: &[f32],
    harmonisch: &mut [f32],
    perkussiv: &mut [f32],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), Trennfehler> {
    let n = FENSTER;
    let frames = kanal.frames();
    let rahmen = rahmenzahl(frames);
    let w = kanal.w;
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    let mut re_h = vec![0.0f64; n];
    let mut im_h = vec![0.0f64; n];
    let mut re_p = vec![0.0f64; n];
    let mut im_p = vec![0.0f64; n];
    // Die Überlappungsringe: zwei Signalsummen und eine Normierung.
    // Beide Stems tragen dasselbe Synthesefenster, also dieselbe Summe der
    // Fensterquadrate — zwei Ringe dafür wären zweimal dieselbe Zahl.
    let mut summe_h = vec![0.0f64; n];
    let mut summe_p = vec![0.0f64; n];
    let mut norm = vec![0.0f64; n];
    let mut maske = vec![0.0f64; BINS];
    let mut zeitfenster = [0.0f32; MEDIAN_ZEIT_RAHMEN];
    let mut freqfenster = [0.0f32; MEDIAN_FREQ_BINS];

    for j in 0..rahmen {
        if j % ABBRUCH_ALLE == 0 && soll_abbrechen() {
            return Err(Trennfehler::Abgebrochen);
        }
        let start = rahmenstart(j);
        kanal.rahmen_lesen(start, &mut re, &mut im);
        fft(&mut re, &mut im);
        masken_zeile(
            betraege,
            rahmen,
            j,
            &mut zeitfenster,
            &mut freqfenster,
            &mut maske,
        );

        for (k, faktor) in maske.iter().enumerate() {
            re_h[k] = re[k] * faktor;
            im_h[k] = im[k] * faktor;
            re_p[k] = re[k] - re_h[k];
            im_p[k] = im[k] - im_h[k];
            // Der gespiegelte Bin. `k = 0` und `k = n/2` haben keinen.
            if k > 0 && k < n / 2 {
                let s = n - k;
                re_h[s] = re[s] * faktor;
                im_h[s] = im[s] * faktor;
                re_p[s] = re[s] - re_h[s];
                im_p[s] = im[s] - im_h[s];
            }
        }

        rueck(&mut re_h, &mut im_h);
        rueck(&mut re_p, &mut im_p);
        let teiler = n as f64;
        for (k, fensterwert) in w.iter().enumerate() {
            let stelle = (start + k as isize).rem_euclid(n as isize) as usize;
            summe_h[stelle] += (re_h[k] / teiler) * fensterwert;
            summe_p[stelle] += (re_p[k] / teiler) * fensterwert;
            norm[stelle] += fensterwert * fensterwert;
        }

        // Fertig sind die `HOP` Samples am Anfang dieses Rahmens.
        for k in 0..HOP {
            let index = start + k as isize;
            let stelle = index.rem_euclid(n as isize) as usize;
            if index >= 0 && (index as usize) < frames {
                let nenner = norm[stelle];
                let ziel = index as usize * kanal.kanaele + kanal.nummer;
                if nenner > 1e-12 {
                    harmonisch[ziel] = (summe_h[stelle] / nenner) as f32;
                    perkussiv[ziel] = (summe_p[stelle] / nenner) as f32;
                }
            }
            summe_h[stelle] = 0.0;
            summe_p[stelle] = 0.0;
            norm[stelle] = 0.0;
        }
    }
    Ok(())
}

/// Rücktransformation über die Konjugation: `ifft(X) = conj(fft(conj(X)))/N`.
///
/// Das Spektrum ist hermitesch, der Imaginärteil des Ergebnisses also nur
/// Rundungsrauschen — gelesen wird deshalb nur der Realteil.
fn rueck(re: &mut [f64], im: &mut [f64]) {
    for x in im.iter_mut() {
        *x = -*x;
    }
    fft(re, im);
}

/// Die harmonische Maske für einen Rahmen, Bin für Bin.
fn masken_zeile(
    betraege: &[f32],
    rahmen: usize,
    j: usize,
    zeitfenster: &mut [f32; MEDIAN_ZEIT_RAHMEN],
    freqfenster: &mut [f32; MEDIAN_FREQ_BINS],
    maske: &mut [f64],
) {
    let halb_z = MEDIAN_ZEIT_RAHMEN / 2;
    let halb_f = MEDIAN_FREQ_BINS / 2;
    let zeile = &betraege[j * BINS..(j + 1) * BINS];
    for k in 0..BINS {
        // Über die Zeit: derselbe Bin in den Nachbarrahmen. Ausserhalb der
        // Matrix steht Stille — dieselbe Randbehandlung wie beim Lesen des
        // Signals, und im Vorlauf ist dort auch wirklich Stille.
        for (d, wert) in zeitfenster.iter_mut().enumerate() {
            let index = j as isize + d as isize - halb_z as isize;
            *wert = if index >= 0 && (index as usize) < rahmen {
                betraege[index as usize * BINS + k]
            } else {
                0.0
            };
        }
        // Über die Frequenz: die Nachbarbins desselben Rahmens.
        for (d, wert) in freqfenster.iter_mut().enumerate() {
            let index = k as isize + d as isize - halb_f as isize;
            *wert = if index >= 0 && (index as usize) < BINS {
                zeile[index as usize]
            } else {
                0.0
            };
        }
        let h = f64::from(median(zeitfenster)).powi(MASKE_POTENZ);
        let p = f64::from(median(freqfenster)).powi(MASKE_POTENZ);
        // Wo beide Schätzungen null sind, ist auch das Signal null. Die
        // Hälfte ist dann die einzige Aufteilung, die keine Seite bevorzugt
        // — und null mal irgendwas bleibt null.
        maske[k] = if h + p > 0.0 { h / (h + p) } else { 0.5 };
    }
}

/// Der Median einer ungeraden Anzahl von Werten.
///
/// `select_nth_unstable_by` sortiert nur so weit, wie es muss, und
/// `total_cmp` gibt auch `NaN` eine feste Stelle — ein `partial_cmp` mit
/// `unwrap` wäre hier die Panik im Analysepfad.
fn median(werte: &mut [f32]) -> f32 {
    debug_assert!(
        werte.len() % 2 == 1,
        "der Median braucht eine ungerade Zahl"
    );
    let mitte = werte.len() / 2;
    let (_, wert, _) = werte.select_nth_unstable_by(mitte, f32::total_cmp);
    *wert
}

/// Der Pegel eines Signals in dBFS (Effektivwert). `0` ergibt `-inf`.
pub fn rms_db(signal: &[f32]) -> f64 {
    if signal.is_empty() {
        return f64::NEG_INFINITY;
    }
    let mut summe = 0.0f64;
    for wert in signal {
        let x = f64::from(*wert);
        if x.is_finite() {
            summe += x * x;
        }
    }
    let rms = (summe / signal.len() as f64).sqrt();
    if rms <= 0.0 {
        return f64::NEG_INFINITY;
    }
    20.0 * rms.log10()
}

/// Der Pegel dessen, was beim Zusammenlegen der Stems nicht wieder das
/// Original ergibt — in dBFS.
///
/// Das ist die Zahl, die der Differenzvergleich der Oberfläche zeigt. Sie
/// beantwortet genau eine Frage: Ist etwas verlorengegangen?
pub fn differenz_db(original: &[f32], stems: &Stems) -> f64 {
    let n = original
        .len()
        .min(stems.harmonisch.len())
        .min(stems.perkussiv.len());
    if n == 0 {
        return f64::NEG_INFINITY;
    }
    let mut summe = 0.0f64;
    for (i, wert) in original.iter().enumerate().take(n) {
        let rest =
            f64::from(stems.harmonisch[i]) + f64::from(stems.perkussiv[i]) - f64::from(*wert);
        if rest.is_finite() {
            summe += rest * rest;
        }
    }
    let rms = (summe / n as f64).sqrt();
    if rms <= 0.0 {
        return f64::NEG_INFINITY;
    }
    20.0 * rms.log10()
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: u32 = 44_100;

    /// Ein gehaltener Sinus mit Klicks darüber. Die Klicks sind kurze, deterministisch
    /// „verrauschte" Bursts: ein einzelnes Sample hätte zu wenig Energie, um überhaupt
    /// gemessen zu werden.
    fn mischung(sekunden: f64) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
        let frames = (f64::from(RATE) * sekunden) as usize;
        let mut ton = vec![0.0f32; frames];
        let mut klicks = vec![0.0f32; frames];
        for (i, wert) in ton.iter_mut().enumerate() {
            let t = i as f64 / f64::from(RATE);
            *wert = (0.5 * (2.0 * std::f64::consts::PI * 220.0 * t).sin()) as f32;
        }
        // Alle 250 ms ein Burst von 3 ms mit abklingender Hüllkurve.
        let abstand = (f64::from(RATE) * 0.25) as usize;
        let laenge = (f64::from(RATE) * 0.003) as usize;
        let mut zufall: u32 = 0x1234_5678;
        let mut start = abstand / 2;
        while start + laenge < frames {
            for k in 0..laenge {
                zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let rausch = f64::from(zufall >> 8) / f64::from(1u32 << 23) - 1.0;
                let huelle = (-(k as f64) / (f64::from(RATE) * 0.0005)).exp();
                klicks[start + k] = (0.6 * rausch * huelle) as f32;
            }
            start += abstand;
        }
        let summe: Vec<f32> = ton.iter().zip(klicks.iter()).map(|(a, b)| a + b).collect();
        (summe, ton, klicks)
    }

    /// Der Pegel einer Frequenz in einem Signal — gemessen mit einer
    /// langen Transformation und damit unabhängig vom geprüften Verfahren.
    fn pegel_bei(signal: &[f32], hz: f64) -> f64 {
        band_pegel(signal, hz - 30.0, hz + 30.0)
    }

    /// Der Pegel eines ganzen Bandes, ebenso gemessen.
    fn band_pegel(signal: &[f32], von_hz: f64, bis_hz: f64) -> f64 {
        let n = 1usize << 15;
        let w = fenster(n);
        let mut re = vec![0.0f64; n];
        let mut im = vec![0.0f64; n];
        let start = signal.len().saturating_sub(n) / 2;
        let laenge = n.min(signal.len().saturating_sub(start));
        for (k, (r, fensterwert)) in re.iter_mut().zip(w.iter()).enumerate().take(laenge) {
            *r = f64::from(signal[start + k]) * fensterwert;
        }
        fft(&mut re, &mut im);
        let fenstersumme: f64 = w.iter().sum();
        let hz_je_bin = f64::from(RATE) / n as f64;
        let von = ((von_hz / hz_je_bin).floor().max(0.0)) as usize;
        let bis = ((bis_hz / hz_je_bin).ceil() as usize).min(n / 2);
        let mut energie = 0.0;
        for k in von..=bis.max(von) {
            let betrag = re[k].hypot(im[k]) * 2.0 / fenstersumme;
            energie += betrag * betrag;
        }
        20.0 * energie.sqrt().max(1e-12).log10()
    }

    #[test]
    fn der_gehaltene_ton_und_die_klicks_gehen_auseinander() {
        let (pcm, _, _) = mischung(4.0);
        let stems = trenne(&pcm, 1, &mut || false).unwrap();

        // Der Ton bei 220 Hz steht im harmonischen Stem.
        let ton_h = pegel_bei(&stems.harmonisch, 220.0);
        let ton_p = pegel_bei(&stems.perkussiv, 220.0);
        // Die Zahlen stehen immer in der Ausgabe, nicht nur in der Fehlermeldung.
        println!("220 Hz: harmonisch {ton_h:.1} dB, perkussiv {ton_p:.1} dB");
        assert!(
            ton_h - ton_p > 20.0,
            "220 Hz: harmonisch {ton_h:.1} dB, perkussiv {ton_p:.1} dB"
        );

        // Und die Klicks im perkussiven. Gemessen wird das Band von 5 bis
        // 15 kHz: Dort hat der reine Sinus nichts zu suchen, jeder Anschlag
        // dagegen alles.
        let hoch_h = band_pegel(&stems.harmonisch, 5_000.0, 15_000.0);
        let hoch_p = band_pegel(&stems.perkussiv, 5_000.0, 15_000.0);
        println!("5-15 kHz: perkussiv {hoch_p:.1} dB, harmonisch {hoch_h:.1} dB");
        assert!(
            hoch_p - hoch_h > 20.0,
            "5-15 kHz: perkussiv {hoch_p:.1} dB, harmonisch {hoch_h:.1} dB"
        );
    }

    #[test]
    fn die_summe_der_stems_ist_wieder_das_original() {
        let (pcm, _, _) = mischung(1.0);
        let stems = trenne(&pcm, 1, &mut || false).unwrap();
        let mut groesster = 0.0f64;
        for (i, wert) in pcm.iter().enumerate() {
            let rest =
                f64::from(stems.harmonisch[i]) + f64::from(stems.perkussiv[i]) - f64::from(*wert);
            groesster = groesster.max(rest.abs());
        }
        let db = differenz_db(&pcm, &stems);
        println!("Rekombination: groesste Abweichung {groesster:e}, Rest {db:.1} dBFS");
        assert!(groesster < 1e-4, "groesste Abweichung {groesster:e}");
        assert!(db < -80.0, "Differenzpegel {db:.1} dBFS");
    }

    #[test]
    fn stereo_behaelt_seine_laenge_und_seine_kanaele() {
        let (mono, _, _) = mischung(0.5);
        let mut pcm = Vec::with_capacity(mono.len() * 2);
        for wert in &mono {
            // Rechts leiser, damit die Kanäle unterscheidbar sind.
            pcm.push(*wert);
            pcm.push(wert * 0.25);
        }
        let stems = trenne(&pcm, 2, &mut || false).unwrap();
        assert_eq!(stems.kanaele, 2);
        assert_eq!(stems.harmonisch.len(), pcm.len());
        assert_eq!(stems.perkussiv.len(), pcm.len());
        let links = pegel_bei(
            &stems
                .harmonisch
                .iter()
                .step_by(2)
                .copied()
                .collect::<Vec<f32>>(),
            220.0,
        );
        let rechts = pegel_bei(
            &stems
                .harmonisch
                .iter()
                .skip(1)
                .step_by(2)
                .copied()
                .collect::<Vec<f32>>(),
            220.0,
        );
        assert!(
            (links - rechts - 12.0).abs() < 2.0,
            "12 dB Unterschied erwartet, gemessen {:.1} dB",
            links - rechts
        );
    }

    #[test]
    fn ein_abbruch_liefert_nichts() {
        let (pcm, _, _) = mischung(0.5);
        let fehler = trenne(&pcm, 1, &mut || true);
        assert_eq!(fehler, Err(Trennfehler::Abgebrochen));
    }

    #[test]
    fn eine_leere_quelle_ist_keine_aufgabe() {
        assert_eq!(trenne(&[], 1, &mut || false), Err(Trennfehler::LeereQuelle));
        assert_eq!(
            trenne(&[0.0, 0.0, 0.0], 2, &mut || false),
            Err(Trennfehler::LeereQuelle)
        );
    }

    #[test]
    fn der_median_nimmt_die_mitte_und_nicht_den_mittelwert() {
        let mut werte = [5.0f32, 1.0, 100.0, 2.0, 3.0];
        assert_eq!(median(&mut werte), 3.0);
    }

    #[test]
    fn stille_bleibt_stille_und_teilt_sich_auf_nichts_auf() {
        let pcm = vec![0.0f32; 8_192];
        let stems = trenne(&pcm, 1, &mut || false).unwrap();
        assert!(stems.harmonisch.iter().all(|x| *x == 0.0));
        assert!(stems.perkussiv.iter().all(|x| *x == 0.0));
        assert_eq!(rms_db(&stems.harmonisch), f64::NEG_INFINITY);
    }
}
