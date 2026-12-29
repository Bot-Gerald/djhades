//! Kurzzeit-Fourier, Maske und Rücktransformation.
//!
//! Analyse-Pfad. Offline, nie im Callback. Reine Funktionen: Sie bekommen Samples
//! und geben Samples oder Bytes zurück; nichts hier öffnet eine Datei, nimmt ein
//! Schloss oder startet einen Thread.
//!
//! ## Das Verfahren Fenster 2048, Hop 512, periodisches Hann, Analyse- *und*
//! Synthesefenster.

use super::fft::fft;

/// Fensterlänge in Samples. Bei 48 kHz sind das 42,7 ms und 23,4 Hz je Bin —
/// fein genug, um einen schmalen Störton von seinen Nachbarn zu trennen, und
/// kurz genug, dass ein Anschlag nicht über einen halben Schlag verschmiert.
pub const FENSTER: usize = 2048;

/// Hop in Samples — ein Viertel des Fensters. Vier überlappende Rahmen sind
/// die kleinste Zahl, mit der das periodische Hann die COLA-Bedingung
/// exakt erfüllt.
pub const HOP: usize = FENSTER / 4;

/// Wieviele Bins eine Transformation liefert (0 bis Nyquist).
pub const BINS: usize = FENSTER / 2 + 1;

/// Der Dezibelbereich, den ein Spektrogrammbyte abbildet: −96 dB bis 0 dB.
/// 96 dB sind der Abstand, den 16-Bit-Material überhaupt trägt.
pub const DB_SPANNE: f64 = 96.0;

/// Das periodische Hann-Fenster der Länge `n`: `0,5·(1 − cos(2πk/n))`.
///
/// Das symmetrische aus `fft.rs` ist hier das falsche: Nur das periodische erfüllt
/// die COLA-Bedingung exakt.
pub fn fenster(n: usize) -> Vec<f64> {
    if n == 0 {
        return Vec::new();
    }
    (0..n)
        .map(|k| 0.5 * (1.0 - (2.0 * std::f64::consts::PI * k as f64 / n as f64).cos()))
        .collect()
}

/// Ein Rechteck in Zeit und Frequenz samt der Verstärkung darin.
///
/// `faktor` ist die Verstärkung innerhalb des Rechtecks. Ausserhalb bleibt es
/// immer bei `1,0` — deshalb ist eine Maske, deren Rechteck neben dem Signal liegt,
/// Sample für Sample die Identität.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Maske {
    pub von_s: f64,
    pub bis_s: f64,
    pub von_hz: f64,
    pub bis_hz: f64,
    pub faktor: f64,
}

impl Maske {
    /// Bringt eine Maske aus dem Netz in einen rechenbaren Zustand.
    ///
    /// Unendliches und `NaN` fallen auf die Ränder zurück, vertauschte
    /// Grenzen werden getauscht, der Faktor wird auf `0..1` geklemmt. Eine
    /// Maske, die danach keine Ausdehnung hat, wirkt nicht — und das ist
    /// richtig so: Ein Rechteck ohne Fläche soll nichts dämpfen.
    pub fn sauber(self) -> Self {
        let zahl = |x: f64, ersatz: f64| if x.is_finite() { x } else { ersatz };
        let mut von_s = zahl(self.von_s, 0.0).max(0.0);
        let mut bis_s = zahl(self.bis_s, 0.0).max(0.0);
        if bis_s < von_s {
            std::mem::swap(&mut von_s, &mut bis_s);
        }
        let mut von_hz = zahl(self.von_hz, 0.0).max(0.0);
        let mut bis_hz = zahl(self.bis_hz, 0.0).max(0.0);
        if bis_hz < von_hz {
            std::mem::swap(&mut von_hz, &mut bis_hz);
        }
        Self {
            von_s,
            bis_s,
            von_hz,
            bis_hz,
            faktor: zahl(self.faktor, 1.0).clamp(0.0, 1.0),
        }
    }

    /// Ob die Maske überhaupt etwas tut.
    pub fn wirkt(&self) -> bool {
        self.bis_s > self.von_s && self.bis_hz > self.von_hz && self.faktor < 1.0
    }

    /// Anteil `0..1`, mit dem eine Stelle im Rechteck liegt — `1` mitten
    /// darin, `0` weit draussen, dazwischen die lineare Rampe über die
    /// Breite von `rand`.
    fn anteil(wert: f64, von: f64, bis: f64, rand: f64) -> f64 {
        if wert >= von && wert <= bis {
            return 1.0;
        }
        if rand <= 0.0 {
            return 0.0;
        }
        let abstand = if wert < von { von - wert } else { wert - bis };
        (1.0 - abstand / rand).max(0.0)
    }
}

/// Die Verstärkungsanteile je Bin, die nicht vom Rahmen abhängen.
///
/// Sie werden einmal gerechnet und dann rahmenweise nur noch mit dem
/// Zeitanteil verrechnet. Der weiche Rand ist genau ein Bin breit.
fn bin_anteile(maske: &Maske, rate: f64) -> Vec<f64> {
    let hz_je_bin = rate / FENSTER as f64;
    (0..BINS)
        .map(|k| Maske::anteil(k as f64 * hz_je_bin, maske.von_hz, maske.bis_hz, hz_je_bin))
        .collect()
}

/// Dämpft `pcm` an Ort und Stelle.
///
/// `pcm` ist verschachtelt (`kanaele` Werte je Frame). Beide Kanäle
/// bekommen dieselbe Maske — ein Störton steht im Raum und nicht auf
/// einer Seite, und zwei verschiedene Masken würden ihn in die Mitte oder
/// nach aussen wandern lassen.
#[cfg(test)]
pub fn daempfe(pcm: &mut [f32], kanaele: usize, rate: u32, maske: &Maske) {
    if kanaele == 0 || rate == 0 || pcm.is_empty() {
        return;
    }
    let maske = maske.sauber();
    if !maske.wirkt() {
        return;
    }
    let w = fenster(FENSTER);
    let anteile = bin_anteile(&maske, f64::from(rate));
    for kanal in 0..kanaele {
        daempfe_kanal(pcm, kanaele, kanal, rate, &maske, &w, &anteile);
    }
}

pub fn daempfe_mit_abbruch(
    pcm: &mut [f32],
    kanaele: usize,
    rate: u32,
    maske: &Maske,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    if kanaele == 0 || rate == 0 || pcm.is_empty() {
        return Ok(());
    }
    let maske = maske.sauber();
    if !maske.wirkt() {
        return Ok(());
    }
    let w = fenster(FENSTER);
    let anteile = bin_anteile(&maske, f64::from(rate));
    for kanal in 0..kanaele {
        daempfe_kanal_mit_abbruch(
            pcm,
            (kanaele, kanal),
            rate,
            &maske,
            &w,
            &anteile,
            soll_abbrechen,
        )?;
    }
    super::pruefe_abbruch(soll_abbrechen)?;
    Ok(())
}

/// Ein Kanal, ein Durchgang. Siehe [`daempfe`].
#[cfg(test)]
fn daempfe_kanal(
    pcm: &mut [f32],
    kanaele: usize,
    kanal: usize,
    rate: u32,
    maske: &Maske,
    w: &[f64],
    anteile: &[f64],
) {
    let n = FENSTER;
    let h = HOP;
    let frames = pcm.len() / kanaele;
    if frames == 0 {
        return;
    }
    // Der Vorlauf ist ein volles Fenster: Damit liegen über dem ersten
    // echten Sample genauso viele Rahmen wie über jedem anderen.
    let vorlauf = n;
    let mut summe = vec![0.0f64; n];
    let mut norm = vec![0.0f64; n];
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    let sekunden_je_frame = 1.0 / f64::from(rate);
    let rand_s = h as f64 * sekunden_je_frame;

    // Rahmen `j` beginnt im gepolsterten Signal bei `j*h`, also im echten
    // bei `j*h − vorlauf`. Gebraucht werden alle Rahmen, die das letzte
    // echte Sample noch berühren.
    let rahmen_max = (vorlauf + frames + n).div_ceil(h);
    for j in 0..rahmen_max {
        let start = j as isize * h as isize - vorlauf as isize;
        for (k, ((r, i), fensterwert)) in re.iter_mut().zip(im.iter_mut()).zip(w.iter()).enumerate()
        {
            let index = start + k as isize;
            let wert = if index >= 0 && (index as usize) < frames {
                f64::from(pcm[index as usize * kanaele + kanal])
            } else {
                0.0
            };
            *r = wert * fensterwert;
            *i = 0.0;
        }
        fft(&mut re, &mut im);

        // Die Mitte des Rahmens ist der Zeitpunkt, für den die Maske gilt.
        let mitte_s = (start as f64 + n as f64 / 2.0) * sekunden_je_frame;
        let zeit = Maske::anteil(mitte_s, maske.von_s, maske.bis_s, rand_s);
        if zeit > 0.0 {
            for (k, anteil) in anteile.iter().enumerate() {
                let g = 1.0 + (maske.faktor - 1.0) * zeit * anteil;
                if (g - 1.0).abs() < f64::EPSILON {
                    continue;
                }
                re[k] *= g;
                im[k] *= g;
                // Der gespiegelte Bin. `k = 0` und `k = n/2` haben keinen.
                if k > 0 && k < n / 2 {
                    re[n - k] *= g;
                    im[n - k] *= g;
                }
            }
        }

        // Rücktransformation über die Konjugation: `ifft(X) =
        // conj(fft(conj(X)))/N`. Das Spektrum ist hermitesch, der
        // Imaginärteil des Ergebnisses also nur Rundungsrauschen.
        for x in im.iter_mut() {
            *x = -*x;
        }
        fft(&mut re, &mut im);
        let teiler = n as f64;
        for (k, (wert, fensterwert)) in re.iter().zip(w.iter()).enumerate() {
            let stelle = (start + k as isize).rem_euclid(n as isize) as usize;
            summe[stelle] += (wert / teiler) * fensterwert;
            norm[stelle] += fensterwert * fensterwert;
        }

        // Fertig sind die `h` Samples am Anfang dieses Rahmens.
        for k in 0..h {
            let index = start + k as isize;
            let stelle = index.rem_euclid(n as isize) as usize;
            if index >= 0 && (index as usize) < frames {
                let nenner = norm[stelle];
                let wert = if nenner > 1e-12 {
                    summe[stelle] / nenner
                } else {
                    0.0
                };
                pcm[index as usize * kanaele + kanal] = wert as f32;
            }
            summe[stelle] = 0.0;
            norm[stelle] = 0.0;
        }
    }
}

fn daempfe_kanal_mit_abbruch(
    pcm: &mut [f32],
    kanalwahl: (usize, usize),
    rate: u32,
    maske: &Maske,
    w: &[f64],
    anteile: &[f64],
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), super::Abgebrochen> {
    let (kanaele, kanal) = kanalwahl;
    let n = FENSTER;
    let h = HOP;
    let frames = pcm.len() / kanaele;
    if frames == 0 {
        return Ok(());
    }
    // Der Vorlauf ist ein volles Fenster: Damit liegen über dem ersten
    // echten Sample genauso viele Rahmen wie über jedem anderen.
    let vorlauf = n;
    let mut summe = vec![0.0f64; n];
    let mut norm = vec![0.0f64; n];
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    let sekunden_je_frame = 1.0 / f64::from(rate);
    let rand_s = h as f64 * sekunden_je_frame;

    // Rahmen `j` beginnt im gepolsterten Signal bei `j*h`, also im echten
    // bei `j*h − vorlauf`. Gebraucht werden alle Rahmen, die das letzte
    // echte Sample noch berühren.
    let rahmen_max = (vorlauf + frames + n).div_ceil(h);
    for j in 0..rahmen_max {
        super::pruefe_abbruch(soll_abbrechen)?;
        let start = j as isize * h as isize - vorlauf as isize;
        for (k, ((r, i), fensterwert)) in re.iter_mut().zip(im.iter_mut()).zip(w.iter()).enumerate()
        {
            let index = start + k as isize;
            let wert = if index >= 0 && (index as usize) < frames {
                f64::from(pcm[index as usize * kanaele + kanal])
            } else {
                0.0
            };
            *r = wert * fensterwert;
            *i = 0.0;
        }
        fft(&mut re, &mut im);

        // Die Mitte des Rahmens ist der Zeitpunkt, für den die Maske gilt.
        let mitte_s = (start as f64 + n as f64 / 2.0) * sekunden_je_frame;
        let zeit = Maske::anteil(mitte_s, maske.von_s, maske.bis_s, rand_s);
        if zeit > 0.0 {
            for (k, anteil) in anteile.iter().enumerate() {
                let g = 1.0 + (maske.faktor - 1.0) * zeit * anteil;
                if (g - 1.0).abs() < f64::EPSILON {
                    continue;
                }
                re[k] *= g;
                im[k] *= g;
                // Der gespiegelte Bin. `k = 0` und `k = n/2` haben keinen.
                if k > 0 && k < n / 2 {
                    re[n - k] *= g;
                    im[n - k] *= g;
                }
            }
        }

        // Rücktransformation über die Konjugation: `ifft(X) =
        // conj(fft(conj(X)))/N`. Das Spektrum ist hermitesch, der
        // Imaginärteil des Ergebnisses also nur Rundungsrauschen.
        for x in im.iter_mut() {
            *x = -*x;
        }
        fft(&mut re, &mut im);
        let teiler = n as f64;
        for (k, (wert, fensterwert)) in re.iter().zip(w.iter()).enumerate() {
            let stelle = (start + k as isize).rem_euclid(n as isize) as usize;
            summe[stelle] += (wert / teiler) * fensterwert;
            norm[stelle] += fensterwert * fensterwert;
        }

        // Fertig sind die `h` Samples am Anfang dieses Rahmens.
        for k in 0..h {
            let index = start + k as isize;
            let stelle = index.rem_euclid(n as isize) as usize;
            if index >= 0 && (index as usize) < frames {
                let nenner = norm[stelle];
                let wert = if nenner > 1e-12 {
                    summe[stelle] / nenner
                } else {
                    0.0
                };
                pcm[index as usize * kanaele + kanal] = wert as f32;
            }
            summe[stelle] = 0.0;
            norm[stelle] = 0.0;
        }
    }
    Ok(())
}

/// Als eigener Wert und nicht als fünf Argumente: Vier davon sind Zahlen
/// ohne Einheit im Namen, und eine vertauschte Spalten-/Zeilenzahl fällt an
/// der Aufrufstelle sonst niemandem auf.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bildwunsch {
    pub von_frame: usize,
    pub bis_frame: usize,
    pub spalten: usize,
    pub zeilen: usize,
    /// Die unterste dargestellte Frequenz in Hertz.
    ///
    /// Die Zeilen liegen logarithmisch, nicht linear — und das ist der Grund, warum
    /// es diese Zahl gibt. Linear verteilt landet bei 24 kHz Nyquist und 128 Zeilen
    /// alles unter 190 Hz in einer Zeile: Der Bass, in dem die halbe Musik steht,
    /// ist dann ein Pixel, und ein 4-kHz-Pfeifton liegt in Zeile 21 von 128.
    pub hz_min: u32,
    /// Die oberste dargestellte Frequenz in Hertz, als ganze Zahl — die
    /// Anzeige wählt sie, und ein Bruchteil eines Hertz macht keinen
    /// Unterschied, den man sähe.
    pub hz_max: u32,
}

impl Bildwunsch {
    /// Die untere Kante einer Zeile in Hertz — die eine Abbildung, die
    /// Engine und Oberflaeche beide benutzen muessen.
    pub fn zeile_hz(&self, zeile: usize) -> f64 {
        let unten = f64::from(self.hz_min.max(1));
        let oben = f64::from(self.hz_max.max(self.hz_min + 1));
        unten * (oben / unten).powf(zeile as f64 / self.zeilen.max(1) as f64)
    }
}

/// Ein Spektrogramm als Bytes: `spalten × zeilen`, spaltenweise, jede Zelle
/// ein Dezibelwert von −96 dB (0) bis 0 dB (255).
///
/// `pcm` ist verschachtelt; gerechnet wird über die Mitte beider Kanäle, weil
/// die Anzeige eine Aussage über den Klang macht und nicht über die Seite. Mehrere
/// Rahmen in derselben Spalte werden zum Maximum zusammengefasst.
#[cfg(test)]
pub fn spektrogramm(pcm: &[f32], kanaele: usize, rate: u32, wunsch: Bildwunsch) -> Vec<u8> {
    let Bildwunsch {
        von_frame,
        bis_frame,
        spalten,
        zeilen,
        hz_min,
        hz_max,
    } = wunsch;
    let mut bild = vec![0u8; spalten.saturating_mul(zeilen)];
    if kanaele == 0 || rate == 0 || spalten == 0 || zeilen == 0 || bis_frame <= von_frame {
        return bild;
    }
    let frames = pcm.len() / kanaele;
    if frames == 0 || hz_max <= hz_min {
        return bild;
    }
    let n = FENSTER;
    let w = fenster(n);
    let fenstersumme: f64 = w.iter().sum();
    if fenstersumme <= 0.0 {
        return bild;
    }
    let hz_je_bin = f64::from(rate) / n as f64;
    // Grösster Wert je Zelle, in linearem Betrag.
    let mut grob = vec![0.0f64; spalten * zeilen];
    // Welche Spalte überhaupt einen Rahmen bekommen hat.
    //
    // Fragt die Anzeige mehr Spalten, als es Rahmen gibt — 512 Spalten auf vier
    // Sekunden sind 7,8 ms je Spalte, der Hop ist 10,7 ms —, bleibt jede vierte leer.
    let mut belegt = vec![false; spalten];
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    let spanne = (bis_frame - von_frame) as f64;

    // Rahmen so legen, dass ihre Mitten den Bereich überdecken.
    let mut mitte = von_frame as isize;
    while mitte < bis_frame as isize {
        let start = mitte - (n as isize) / 2;
        for (k, ((r, i), fensterwert)) in re.iter_mut().zip(im.iter_mut()).zip(w.iter()).enumerate()
        {
            let index = start + k as isize;
            let wert = if index >= 0 && (index as usize) < frames {
                let basis = index as usize * kanaele;
                if kanaele == 1 {
                    f64::from(pcm[basis])
                } else {
                    (f64::from(pcm[basis]) + f64::from(pcm[basis + 1])) * 0.5
                }
            } else {
                0.0
            };
            *r = wert * fensterwert;
            *i = 0.0;
        }
        fft(&mut re, &mut im);

        let spalte = ((((mitte - von_frame as isize) as f64 / spanne) * spalten as f64) as usize)
            .min(spalten - 1);
        belegt[spalte] = true;
        // Zeilenweise und nicht binweise. Unten ist eine Zeile schmaler als ein Bin
        // (bei 20 Hz sind es 2 Hz gegen 23 Hz) — wer ueber die Bins laeuft, laesst dort
        // jede zweite Zeile schwarz.
        for zeile in 0..zeilen {
            let unten = wunsch.zeile_hz(zeile);
            let oben = wunsch.zeile_hz(zeile + 1);
            let von_bin = ((unten / hz_je_bin).floor() as usize).min(BINS - 1);
            let bis_bin = ((oben / hz_je_bin).ceil() as usize)
                .max(von_bin + 1)
                .min(BINS);
            let mut groesster = 0.0f64;
            for k in von_bin..bis_bin {
                // Auf einen Vollausschlag normiert: Ein Sinus mit Amplitude
                // 1 trifft mit 0 dB ins Bild.
                let betrag = re[k].hypot(im[k]) * 2.0 / fenstersumme;
                if betrag > groesster {
                    groesster = betrag;
                }
            }
            let zelle = &mut grob[spalte * zeilen + zeile];
            if groesster > *zelle {
                *zelle = groesster;
            }
        }
        mitte += HOP as isize;
    }

    // Leere Spalten von links auffüllen; ist die erste leer, von rechts.
    let erste_belegte = belegt.iter().position(|b| *b);
    if let Some(erste) = erste_belegte {
        for spalte in (0..erste).rev() {
            let (links, rechts) = grob.split_at_mut((spalte + 1) * zeilen);
            links[spalte * zeilen..].copy_from_slice(&rechts[..zeilen]);
        }
        for spalte in (erste + 1)..spalten {
            if belegt[spalte] {
                continue;
            }
            let (links, rechts) = grob.split_at_mut(spalte * zeilen);
            rechts[..zeilen].copy_from_slice(&links[(spalte - 1) * zeilen..]);
        }
    }

    for (ziel, betrag) in bild.iter_mut().zip(grob.iter()) {
        *ziel = db_byte(*betrag);
    }
    bild
}

pub fn spektrogramm_mit_abbruch(
    pcm: &[f32],
    kanaele: usize,
    rate: u32,
    wunsch: Bildwunsch,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<u8>, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let Bildwunsch {
        von_frame,
        bis_frame,
        spalten,
        zeilen,
        hz_min,
        hz_max,
    } = wunsch;
    let mut bild = vec![0u8; spalten.saturating_mul(zeilen)];
    if kanaele == 0 || rate == 0 || spalten == 0 || zeilen == 0 || bis_frame <= von_frame {
        return Ok(bild);
    }
    let frames = pcm.len() / kanaele;
    if frames == 0 || hz_max <= hz_min {
        return Ok(bild);
    }
    let n = FENSTER;
    let w = fenster(n);
    let fenstersumme: f64 = w.iter().sum();
    if fenstersumme <= 0.0 {
        return Ok(bild);
    }
    let hz_je_bin = f64::from(rate) / n as f64;
    // Grösster Wert je Zelle, in linearem Betrag.
    let mut grob = vec![0.0f64; spalten * zeilen];
    // Welche Spalte überhaupt einen Rahmen bekommen hat.
    //
    // Fragt die Anzeige mehr Spalten, als es Rahmen gibt — 512 Spalten auf vier
    // Sekunden sind 7,8 ms je Spalte, der Hop ist 10,7 ms —, bleibt jede vierte leer.
    let mut belegt = vec![false; spalten];
    let mut re = vec![0.0f64; n];
    let mut im = vec![0.0f64; n];
    let spanne = (bis_frame - von_frame) as f64;

    // Rahmen so legen, dass ihre Mitten den Bereich überdecken.
    let mut mitte = von_frame as isize;
    while mitte < bis_frame as isize {
        super::pruefe_abbruch(soll_abbrechen)?;
        let start = mitte - (n as isize) / 2;
        for (k, ((r, i), fensterwert)) in re.iter_mut().zip(im.iter_mut()).zip(w.iter()).enumerate()
        {
            let index = start + k as isize;
            let wert = if index >= 0 && (index as usize) < frames {
                let basis = index as usize * kanaele;
                if kanaele == 1 {
                    f64::from(pcm[basis])
                } else {
                    (f64::from(pcm[basis]) + f64::from(pcm[basis + 1])) * 0.5
                }
            } else {
                0.0
            };
            *r = wert * fensterwert;
            *i = 0.0;
        }
        fft(&mut re, &mut im);

        let spalte = ((((mitte - von_frame as isize) as f64 / spanne) * spalten as f64) as usize)
            .min(spalten - 1);
        belegt[spalte] = true;
        // Zeilenweise und nicht binweise. Unten ist eine Zeile schmaler als ein Bin
        // (bei 20 Hz sind es 2 Hz gegen 23 Hz) — wer ueber die Bins laeuft, laesst dort
        // jede zweite Zeile schwarz.
        for zeile in 0..zeilen {
            let unten = wunsch.zeile_hz(zeile);
            let oben = wunsch.zeile_hz(zeile + 1);
            let von_bin = ((unten / hz_je_bin).floor() as usize).min(BINS - 1);
            let bis_bin = ((oben / hz_je_bin).ceil() as usize)
                .max(von_bin + 1)
                .min(BINS);
            let mut groesster = 0.0f64;
            for k in von_bin..bis_bin {
                // Auf einen Vollausschlag normiert: Ein Sinus mit Amplitude
                // 1 trifft mit 0 dB ins Bild.
                let betrag = re[k].hypot(im[k]) * 2.0 / fenstersumme;
                if betrag > groesster {
                    groesster = betrag;
                }
            }
            let zelle = &mut grob[spalte * zeilen + zeile];
            if groesster > *zelle {
                *zelle = groesster;
            }
        }
        mitte += HOP as isize;
    }

    // Leere Spalten von links auffüllen; ist die erste leer, von rechts.
    let erste_belegte = belegt.iter().position(|b| *b);
    if let Some(erste) = erste_belegte {
        for spalte in (0..erste).rev() {
            super::pruefe_abbruch(soll_abbrechen)?;
            let (links, rechts) = grob.split_at_mut((spalte + 1) * zeilen);
            links[spalte * zeilen..].copy_from_slice(&rechts[..zeilen]);
        }
        for spalte in (erste + 1)..spalten {
            super::pruefe_abbruch(soll_abbrechen)?;
            if belegt[spalte] {
                continue;
            }
            let (links, rechts) = grob.split_at_mut(spalte * zeilen);
            rechts[..zeilen].copy_from_slice(&links[(spalte - 1) * zeilen..]);
        }
    }

    for (index, (ziel, betrag)) in bild.iter_mut().zip(grob.iter()).enumerate() {
        if index % 4096 == 0 {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        *ziel = db_byte(*betrag);
    }
    super::pruefe_abbruch(soll_abbrechen)?;
    Ok(bild)
}

/// Rechnet einen linearen Betrag in ein Anzeigebyte um: −96 dB wird 0,
/// 0 dB wird 255.
pub fn db_byte(betrag: f64) -> u8 {
    if !betrag.is_finite() || betrag <= 0.0 {
        return 0;
    }
    let db = 20.0 * betrag.log10();
    let anteil = (db + DB_SPANNE) / DB_SPANNE;
    (anteil.clamp(0.0, 1.0) * 255.0).round() as u8
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spektrumbild_cancel_im_rahmen_und_false_bytegleich() {
        let pcm = sinus(12_000, 48_000, 1000.0, 0.5);
        let wunsch = Bildwunsch {
            von_frame: 0,
            bis_frame: 12_000,
            spalten: 32,
            zeilen: 64,
            hz_min: 20,
            hz_max: 24_000,
        };
        let mut checks = 0;
        assert_eq!(
            spektrogramm_mit_abbruch(&pcm, 1, 48_000, wunsch, &mut || {
                checks += 1;
                checks == 3
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(checks, 3, "erster Bildrahmen gerechnet");
        assert_eq!(
            spektrogramm_mit_abbruch(&pcm, 1, 48_000, wunsch, &mut || false).unwrap(),
            spektrogramm(&pcm, 1, 48_000, wunsch)
        );
    }

    #[test]
    fn daempfung_cancel_nach_echtem_pcm_fortschritt_und_false_bitgleich() {
        let original = sinus(16_000, 48_000, 4000.0, 0.5);
        let maske = Maske {
            von_s: 0.0,
            bis_s: 1.0,
            von_hz: 3900.0,
            bis_hz: 4100.0,
            faktor: 0.0,
        };
        let mut teil = original.clone();
        let mut checks = 0;
        assert_eq!(
            daempfe_mit_abbruch(&mut teil, 1, 48_000, &maske, &mut || {
                checks += 1;
                checks == 14
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(checks, 14);
        assert!(
            teil[..512]
                .iter()
                .zip(&original[..512])
                .any(|(a, b)| a.to_bits() != b.to_bits())
        );
        assert_eq!(
            &teil[8192..],
            &original[8192..],
            "spaeteres PCM wurde noch nicht geschrieben"
        );
        let mut alt = original.clone();
        let mut neu = original;
        daempfe(&mut alt, 1, 48_000, &maske);
        daempfe_mit_abbruch(&mut neu, 1, 48_000, &maske, &mut || false).unwrap();
        assert_eq!(
            neu.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            alt.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
    }

    /// Ein Sinus als Monoreihe.
    fn sinus(frames: usize, rate: u32, hz: f64, amplitude: f64) -> Vec<f32> {
        (0..frames)
            .map(|i| {
                (amplitude * (2.0 * std::f64::consts::PI * hz * i as f64 / f64::from(rate)).sin())
                    as f32
            })
            .collect()
    }

    /// Die gemessene Summe der Fensterquadrate in der Mitte eines langen
    /// Signals — der Wert, den die COLA-Bedingung vorhersagt.
    fn cola_summe(n: usize, hop: usize) -> f64 {
        let w = fenster(n);
        let mitte = n as isize; // weit genug innen
        let mut s = 0.0;
        let mut start = 0isize;
        while start < 2 * n as isize {
            let k = mitte - start;
            if k >= 0 && (k as usize) < n {
                s += w[k as usize] * w[k as usize];
            }
            start += hop as isize;
        }
        s
    }

    /// Der Pegel einer Frequenz in einem Signal.
    fn pegel_bei(signal: &[f32], kanaele: usize, kanal: usize, rate: u32, hz: f64) -> f64 {
        let n = 1usize << 15;
        let frames = signal.len() / kanaele;
        let w = fenster(n);
        let mut re = vec![0.0f64; n];
        let mut im = vec![0.0f64; n];
        // Aus der Mitte des Signals, damit Ein- und Ausschwingen nicht
        // mitgemessen werden.
        let start = frames.saturating_sub(n) / 2;
        let laenge = n.min(frames.saturating_sub(start));
        for (k, (r, fensterwert)) in re.iter_mut().zip(w.iter()).enumerate().take(laenge) {
            *r = f64::from(signal[(start + k) * kanaele + kanal]) * fensterwert;
        }
        fft(&mut re, &mut im);
        let fenstersumme: f64 = w.iter().sum();
        // Fuenf Bins um die Zielfrequenz, damit ein Ton zwischen zwei Bins
        // nicht kuenstlich leise erscheint.
        let bin = (hz * n as f64 / f64::from(rate)).round() as usize;
        let mut energie = 0.0;
        for k in bin.saturating_sub(2)..=(bin + 2).min(n / 2) {
            let b = re[k].hypot(im[k]) * 2.0 / fenstersumme;
            energie += b * b;
        }
        20.0 * energie.sqrt().max(1e-12).log10()
    }

    #[test]
    fn hann_ist_periodisch_und_erfuellt_cola() {
        let w = fenster(8);
        assert!(w[0].abs() < 1e-12, "beginnt bei null");
        // Periodisch heisst: w[n/2] = 1 und w ist um n/2 symmetrisch.
        assert!((w[4] - 1.0).abs() < 1e-12, "Mitte: {}", w[4]);
        for k in 1..4 {
            assert!((w[k] - w[8 - k]).abs() < 1e-12, "unsymmetrisch bei {k}");
        }
        let s = cola_summe(FENSTER, HOP);
        assert!(
            (s - 1.5).abs() < 1e-12,
            "Summe der Fensterquadrate: {s} statt 1,5"
        );
    }

    #[test]
    fn maske_mit_faktor_eins_ist_die_identitaet() {
        let rate = 48_000;
        let original = sinus(20_000, rate, 440.0, 0.5);
        let mut pcm = original.clone();
        // `daempfe` steigt bei Faktor 1 frueh aus - hier wird der ganze Weg
        // gebraucht, also geht der Test an `daempfe_kanal` vorbei.
        let maske = Maske {
            von_s: 0.0,
            bis_s: 1.0,
            von_hz: 0.0,
            bis_hz: 24_000.0,
            faktor: 1.0,
        };
        let w = fenster(FENSTER);
        let anteile = bin_anteile(&maske, f64::from(rate));
        daempfe_kanal(&mut pcm, 1, 0, rate, &maske, &w, &anteile);
        let mut groesster = 0.0f64;
        for (a, b) in original.iter().zip(pcm.iter()) {
            groesster = groesster.max(f64::from(*a - *b).abs());
        }
        assert!(
            groesster < 1e-6,
            "STFT/ISTFT ist nicht die Identitaet: groesster Fehler {groesster}"
        );
    }

    #[test]
    fn schmaler_stoerton_verschwindet_und_der_nutzton_bleibt() {
        let rate = 48_000;
        let frames = 96_000; // zwei Sekunden
        let nutz = sinus(frames, rate, 200.0, 0.5);
        // Der Stoerton liegt 20 dB darunter.
        let stoer = sinus(frames, rate, 4_000.0, 0.05);
        let mut pcm: Vec<f32> = nutz.iter().zip(stoer.iter()).map(|(a, b)| a + b).collect();

        let vorher_nutz = pegel_bei(&pcm, 1, 0, rate, 200.0);
        let vorher_stoer = pegel_bei(&pcm, 1, 0, rate, 4_000.0);

        daempfe(
            &mut pcm,
            1,
            rate,
            &Maske {
                von_s: 0.0,
                bis_s: 2.0,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
        );

        let nachher_nutz = pegel_bei(&pcm, 1, 0, rate, 200.0);
        let nachher_stoer = pegel_bei(&pcm, 1, 0, rate, 4_000.0);

        assert!(
            vorher_stoer - nachher_stoer > 40.0,
            "Stoerton nur um {:.1} dB gedaempft ({vorher_stoer:.1} -> {nachher_stoer:.1})",
            vorher_stoer - nachher_stoer
        );
        assert!(
            (vorher_nutz - nachher_nutz).abs() < 0.1,
            "der Nutzton hat sich um {:.3} dB veraendert",
            vorher_nutz - nachher_nutz
        );
    }

    #[test]
    fn beide_kanaele_bekommen_dieselbe_maske() {
        let rate = 48_000;
        let frames = 48_000;
        let nutz = sinus(frames, rate, 200.0, 0.5);
        let stoer = sinus(frames, rate, 4_000.0, 0.05);
        let mut pcm = Vec::with_capacity(frames * 2);
        for (a, b) in nutz.iter().zip(stoer.iter()) {
            pcm.push(a + b);
            pcm.push(a + b);
        }
        let vorher = pegel_bei(&pcm, 2, 0, rate, 4_000.0);
        daempfe(
            &mut pcm,
            2,
            rate,
            &Maske {
                von_s: 0.0,
                bis_s: 1.0,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
        );
        let links = pegel_bei(&pcm, 2, 0, rate, 4_000.0);
        let rechts = pegel_bei(&pcm, 2, 1, rate, 4_000.0);
        assert!(vorher - links > 40.0, "links nur {:.1} dB", vorher - links);
        assert!(
            (links - rechts).abs() < 0.01,
            "die Kanaele wurden verschieden behandelt: {links:.3} gegen {rechts:.3}"
        );
    }

    #[test]
    fn eine_maske_neben_dem_signal_aendert_nichts() {
        // Die Kontrolle zum Test darueber: Dasselbe Rechteck, nur an einer
        // anderen Stelle - dann muss der Stoerton unveraendert stehen
        // bleiben. Ohne sie koennte der Test oben auch bestehen, wenn die
        // Maske alles daempfte.
        let rate = 48_000;
        let frames = 96_000;
        let nutz = sinus(frames, rate, 200.0, 0.5);
        let stoer = sinus(frames, rate, 4_000.0, 0.05);
        let mut pcm: Vec<f32> = nutz.iter().zip(stoer.iter()).map(|(a, b)| a + b).collect();
        let vorher = pegel_bei(&pcm, 1, 0, rate, 4_000.0);
        daempfe(
            &mut pcm,
            1,
            rate,
            &Maske {
                von_s: 0.0,
                bis_s: 2.0,
                von_hz: 9_000.0,
                bis_hz: 10_000.0,
                faktor: 0.0,
            },
        );
        let nachher = pegel_bei(&pcm, 1, 0, rate, 4_000.0);
        assert!(
            (vorher - nachher).abs() < 0.1,
            "ein fremdes Rechteck hat den Stoerton um {:.3} dB bewegt",
            vorher - nachher
        );
    }

    #[test]
    fn nur_der_gewaehlte_zeitabschnitt_wird_gedaempft() {
        let rate = 48_000;
        let frames = 192_000; // vier Sekunden
        let mut pcm = sinus(frames, rate, 4_000.0, 0.25);
        daempfe(
            &mut pcm,
            1,
            rate,
            &Maske {
                von_s: 2.5,
                bis_s: 3.5,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
        );
        let spitze =
            |von: usize, bis: usize| pcm[von..bis].iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            spitze(0, 48_000) > 0.2,
            "der Anfang wurde mitgedaempft: {}",
            spitze(0, 48_000)
        );
        assert!(
            spitze(139_000, 158_000) < 0.02,
            "der gewaehlte Abschnitt ist nicht still: {}",
            spitze(139_000, 158_000)
        );
        assert!(
            spitze(180_000, 192_000) > 0.2,
            "das Ende wurde mitgedaempft: {}",
            spitze(180_000, 192_000)
        );
    }

    #[test]
    fn das_spektrogramm_zeigt_den_ton_in_seiner_zeile() {
        let rate = 48_000;
        let frames = 48_000;
        let pcm = sinus(frames, rate, 4_000.0, 1.0);
        let spalten = 16;
        let zeilen = 128;
        let wunsch = Bildwunsch {
            von_frame: 0,
            bis_frame: frames,
            spalten,
            zeilen,
            hz_min: 20,
            hz_max: 24_000,
        };
        let bild = spektrogramm(&pcm, 1, rate, wunsch);
        assert_eq!(bild.len(), spalten * zeilen);
        // Logarithmisch: 4 kHz liegen bei ln(200)/ln(1200) der Hoehe.
        let zeile = (zeilen as f64 * (4_000.0f64 / 20.0).ln() / (24_000.0f64 / 20.0).ln()) as usize;
        for spalte in 0..spalten {
            let treffer = bild[spalte * zeilen + zeile];
            assert!(
                treffer > 200,
                "Spalte {spalte}: der Ton steht nur mit {treffer} da"
            );
            // Fuenf Zeilen darueber ist nichts mehr — ausser ganz am Rand.
            //
            // Die erste und die letzte Spalte sind ehrlich breiter.
            if spalte == 0 || spalte + 1 == spalten {
                continue;
            }
            let daneben = bild[spalte * zeilen + zeile + 5];
            assert!(
                daneben < 100,
                "Spalte {spalte}: neben dem Ton steht {daneben}"
            );
        }
    }

    #[test]
    fn mehr_spalten_als_rahmen_lassen_keine_luecke() {
        // Der gestreifte Balken. 512 Spalten auf eine halbe Sekunde sind 0,98 ms je
        // Spalte, der Hop ist 10,7 ms - neun von zehn Spalten bekommen also gar keinen
        // Rahmen.
        let rate = 48_000;
        let frames = 24_000;
        let pcm = sinus(frames, rate, 1_000.0, 0.5);
        let spalten = 512;
        let zeilen = 128;
        let bild = spektrogramm(
            &pcm,
            1,
            rate,
            Bildwunsch {
                von_frame: 0,
                bis_frame: frames,
                spalten,
                zeilen,
                hz_min: 20,
                hz_max: 24_000,
            },
        );
        let zeile = (zeilen as f64 * (1_000.0f64 / 20.0).ln() / (24_000.0f64 / 20.0).ln()) as usize;
        let luecken = (0..spalten)
            .filter(|spalte| bild[spalte * zeilen + zeile] < 100)
            .count();
        assert!(luecken <= 2, "{luecken} von {spalten} Spalten sind leer");
        // Kontrolle: Derselbe Melder muss in einer stillen Zeile alle
        // Spalten finden - sonst misst er nichts.
        let still = (0..spalten)
            .filter(|spalte| bild[spalte * zeilen + zeile + 20] < 100)
            .count();
        assert_eq!(still, spalten, "die stille Zeile ist nicht still");
    }

    #[test]
    fn db_byte_trifft_seine_raender() {
        assert_eq!(db_byte(0.0), 0, "Stille");
        assert_eq!(db_byte(1.0), 255, "Vollausschlag");
        // −48 dB liegen genau in der Mitte der Skala.
        let mitte = db_byte(10f64.powf(-48.0 / 20.0));
        assert!((i32::from(mitte) - 128).abs() <= 1, "Mitte: {mitte}");
    }
}
