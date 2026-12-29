//! Die Auflösungspyramide für die Detailwelle im Schnitt.
//!
//! Analyse-Pfad. Läuft offline auf einem Worker-Thread, nie im Callback.
//! Gerechnet wird aus demselben `symphonia`-Puffer, den auch die Wiedergabe benutzt
//! — ein zweiter Decoder verschöbe die Anzeige bei MP3 um rund 1105 Samples.
//!
//! ## Warum genau eine gerechnete Stufe
//!
//! Im Speicher liegt eine Stufe von [`BASIS_FRAMES`] Frames je Spalte; die
//! gröberen Stufen entstehen bei jeder Anfrage daraus.

use super::waveform::db_anteil;
use crate::decode::TrackPuffer;

/// Dateikennung am Anfang jeder Ausschnitt-Antwort.
pub const MAGIC: [u8; 4] = *b"HWP1";

/// Formatversion. Wird erhöht, sobald sich die Bedeutung der Bytes ändert.
pub const VERSION: u16 = 1;

/// Größe des Kopfes in Byte.
pub const KOPF_BYTES: usize = 32;

/// Byte je Spalte ohne Farbe: `[lmin, lmax, rmin, rmax, lrms, rrms]`.
pub const BYTES_PRO_SPALTE: usize = 6;

/// Bit 0 der Flags: je Spalte stehen drei Bandwerte hinter der Huellkurve.
///
/// Ein Flag und keine hoehere Version.
pub const FLAG_FARBE: u16 = 1 << 0;

/// Bit 1 der Flags: je Spalte steht ein Onset-Byte hinter der Farbe.
///
/// Dieselbe Überlegung wie bei Bit 0, eine Stufe weiter.
///
/// ```text
/// Flags 0 -> 6 Byte    Flags 1 -> 9 Byte
/// Flags 2 -> 7 Byte    Flags 3 -> 10 Byte
/// ```
pub const FLAG_ONSETS: u16 = 1 << 1;

/// Byte je Spalte für eine Flag-Kombination.
///
/// Eine Funktion und keine drei weiteren Konstanten: Die Schrittweite ist eine
/// Rechnung aus zwei Bits, und vier Namen für vier Summen wären vier Stellen, an denen
/// dieselbe Zahl falsch stehen kann.
///
/// Eine Zeile je Spalte und nicht Bloecke hintereinander: Die Kachel liest beim
/// Zeichnen Spalte fuer Spalte.
pub const fn bytes_pro_spalte(mit_farbe: bool, mit_onsets: bool) -> usize {
    BYTES_PRO_SPALTE
        + if mit_farbe { super::farbe::BAENDER } else { 0 }
        + if mit_onsets { 1 } else { 0 }
}

/// Frames je Spalte der gerechneten Basisstufe.
///
/// 64 bei 44,1 kHz sind 1,45 ms — feiner als die 128 der Miniatur, weil die
/// Detailwelle beim tiefsten Zoom einzelne Anschläge zeigen soll. Ein
/// Fünf-Minuten-Track ergibt damit rund 207.000 Spalten zu 28 Byte, also 5,52 MiB
/// im Speicher — 24 Byte Hüllkurve, drei Byte Farbe, eines für den Onset.
pub const BASIS_FRAMES: u32 = 64;

/// Die Stufen, die ausgeliefert werden — Frames je Spalte.
///
/// Jede ist ein ganzzahliges Vielfaches der vorigen, sonst ließe sich die
/// gröbere nicht ohne Rest aus der feineren zusammenfassen.
pub const STUFEN: [u32; 3] = [BASIS_FRAMES, 512, 4096];

/// Eine Spalte der Basisstufe: die Hüllkurve beider Kanäle.
///
/// Getrennt nach links und rechts, weil die Detailwelle links oben und rechts unten
/// zeichnet. Ein Mono-Downmix löschte gegenphasigen Bass aus — und genau der
/// Unterschied zwischen den Kanälen ist hier der Inhalt.
#[derive(Debug, Clone, Copy, Default)]
struct Spalte {
    lmin: f32,
    lmax: f32,
    rmin: f32,
    rmax: f32,
    lrms: f32,
    rrms: f32,
    /// Die drei Bandspitzen, 0–255 auf der Kennlinie der Miniatur.
    ///
    /// Als `u8` und nicht als `f32`: Sie werden ohnehin quantisiert ausgeliefert, und
    /// weil `db_anteil` streng monoton steigt, ist das Maximum zweier Bytes dasselbe
    /// Byte wie die Quantisierung des Maximums. Die Aggregation auf die gröberen Stufen
    /// bleibt damit exakt, spart aber neun von zwölf Byte.
    tief: u8,
    mitte: u8,
    hoch: u8,
    /// Der stärkste Anschlag, der in diese Spalte fällt — 0 heisst keiner.
    ///
    /// Dieselbe Monotonie wie oben: Das Maximum zweier Bytes ist das Byte des Maximums,
    /// die Aggregation auf die gröberen Stufen ist damit exakt.
    onset: u8,
}

/// Die gerechnete Basisstufe eines Tracks.
#[derive(Debug)]
pub struct Pyramide {
    abtastrate: u32,
    /// Frames nach dem Trimmen von Encoder-Delay und Padding.
    frames: u64,
    basis: Vec<Spalte>,
}

impl Pyramide {
    /// Rechnet die Basisstufe aus einem dekodierten Track, mit Anschlägen. Nur für Tests: Das Programm sagt
    /// über [`Pyramide::rechne_mit`], ob es die Anschläge braucht.
    #[cfg(test)]
    pub fn rechne(puffer: &TrackPuffer) -> Self {
        Self::rechne_mit(puffer, true)
    }

    /// Rechnet die Basisstufe; die Anschläge nur, wenn `mit_onsets`.
    ///
    /// Ohne sie bleibt das Onset-Byte jeder Spalte 0 — [`Pyramide::nach_bytes`] schreibt es dann ohnehin nicht.
    /// Hüllkurve und Farben sind dieselben.
    pub fn rechne_mit(puffer: &TrackPuffer, mit_onsets: bool) -> Self {
        let schritt = BASIS_FRAMES as usize;
        let frames = puffer.frames();
        let anzahl = frames.div_ceil(schritt);

        let mut basis = Vec::with_capacity(anzahl);
        for spalte in 0..anzahl {
            let von = spalte * schritt;
            let bis = (von + schritt).min(frames);
            let mut s = Spalte::default();
            let mut lsumme = 0.0f64;
            let mut rsumme = 0.0f64;
            let mut gezaehlt = 0u32;
            for i in von..bis {
                let (links, rechts) = puffer.frame(i);
                // NaN und Unendlich aus einer kaputten Datei dürfen die
                // Anzeige nicht vergiften — dieselbe Vorsicht wie in
                // `waveform.rs`.
                if links.is_finite() {
                    s.lmin = s.lmin.min(links);
                    s.lmax = s.lmax.max(links);
                    lsumme += f64::from(links) * f64::from(links);
                }
                if rechts.is_finite() {
                    s.rmin = s.rmin.min(rechts);
                    s.rmax = s.rmax.max(rechts);
                    rsumme += f64::from(rechts) * f64::from(rechts);
                }
                gezaehlt += 1;
            }
            if gezaehlt > 0 {
                let n = f64::from(gezaehlt);
                s.lrms = (lsumme / n).sqrt() as f32;
                s.rrms = (rsumme / n).sqrt() as f32;
            }
            basis.push(s);
        }

        // Die Farbe kommt aus derselben Filterbank wie die Miniatur des Decks, nur auf dem
        // feineren Raster — und aus demselben Decoder-Puffer, sonst verschöbe sie sich
        // bei MP3 um 1105 Samples gegen die Hüllkurve daneben.
        if let Some(baender) = super::farbe::band_spitzen(puffer, schritt) {
            for (s, drei) in basis.iter_mut().zip(baender.iter()) {
                s.tief = drei[0];
                s.mitte = drei[1];
                s.hoch = drei[2];
            }
        }

        // Und die Anschläge — aus derselben Onset-Kurve, die auch die Tempo-Analyse
        // benutzt (`onset::berechne`). Ein zweiter, billigerer Detektor daneben wäre eine
        // zweite Wahrheit über denselben Track.
        if mit_onsets {
            for o in super::onset::spitzen(&super::onset::berechne(puffer)) {
                let i = (o.frame / u64::from(BASIS_FRAMES)) as usize;
                if let Some(s) = basis.get_mut(i) {
                    s.onset = s.onset.max(o.staerke);
                }
            }
        }

        Self {
            abtastrate: puffer.abtastrate(),
            frames: frames as u64,
            basis,
        }
    }

    /// Der sichtbare Zeitbereich, aggregiert auf die passende Stufe.
    ///
    /// Gewählt wird die feinste Stufe, deren Spaltenzahl noch in
    /// `spalten` passt. Reicht auch die gröbste nicht, wird sie trotzdem
    /// genommen: Mehr Spalten kosten sechs Byte je Stück, eine abgeschnittene
    /// Welle kostet die Aussage.
    #[cfg(test)]
    pub fn ausschnitt(&self, von_s: f64, bis_s: f64, spalten: u32) -> Ausschnitt {
        let fs = f64::from(self.abtastrate.max(1));
        let von_frame = sekunden_zu_frame(von_s, fs).min(self.frames);
        let bis_frame = sekunden_zu_frame(bis_s.max(von_s), fs)
            .max(von_frame)
            .min(self.frames);
        self.ausschnitt_frames(von_frame, bis_frame, spalten, None)
    }

    /// Dasselbe in Frames, und auf Wunsch mit vorgegebener Stufe.
    ///
    /// `ressourcen/wellenfenster.rs` wählt die Stufe eines langen Bereichs global in
    /// Frames und zerlegt ihn in PCM-Teilfenster. Mit `stufe` sagt der Aufrufer, was er
    /// entschieden hat (ein Wert aus `STUFEN`, sonst wird gewählt wie ohne); ohne wählt
    /// die Pyramide die feinste Stufe, deren Spaltenzahl passt.
    pub fn ausschnitt_frames(
        &self,
        von_frame: u64,
        bis_frame: u64,
        spalten: u32,
        stufe: Option<u32>,
    ) -> Ausschnitt {
        let von_frame = von_frame.min(self.frames);
        let bis_frame = bis_frame.max(von_frame).min(self.frames);

        // Die Basisspalten, die den Bereich berühren.
        let schritt = u64::from(BASIS_FRAMES);
        let b_von = (von_frame / schritt) as usize;
        let b_bis = (bis_frame.div_ceil(schritt) as usize).min(self.basis.len());

        let gewaehlt = match stufe.filter(|s| STUFEN.contains(s)) {
            Some(vorgabe) => vorgabe,
            None => {
                // Die feinste Stufe, deren Spaltenzahl passt. Die Zahl wird
                // für jede Stufe echt ausgerechnet und nicht geschätzt: Durch
                // die absolute Rastung kann eine Gruppe mehr anfallen, als
                // eine Division ergäbe.
                let gewuenscht = spalten.max(1) as usize;
                let mut gewaehlt = STUFEN[STUFEN.len() - 1];
                for stufe in STUFEN {
                    let gruppe = (stufe / BASIS_FRAMES) as usize;
                    let (g_von, g_bis) = self.gruppen(b_von, b_bis, gruppe);
                    if g_bis - g_von <= gewuenscht {
                        gewaehlt = stufe;
                        break;
                    }
                }
                gewaehlt
            }
        };

        let gruppe = (gewaehlt / BASIS_FRAMES) as usize;
        let (g_von, g_bis) = self.gruppen(b_von, b_bis, gruppe);

        let mut werte = Vec::with_capacity(g_bis.saturating_sub(g_von));
        let mut farben = Vec::with_capacity(g_bis.saturating_sub(g_von));
        let mut onsets = Vec::with_capacity(g_bis.saturating_sub(g_von));
        for g in g_von..g_bis {
            let von = g * gruppe;
            let bis = ((g + 1) * gruppe).min(self.basis.len());
            let mut lmin = 0.0f32;
            let mut lmax = 0.0f32;
            let mut rmin = 0.0f32;
            let mut rmax = 0.0f32;
            let mut lq = 0.0f64;
            let mut rq = 0.0f64;
            let mut tief = 0u8;
            let mut mitte = 0u8;
            let mut hoch = 0u8;
            let mut onset = 0u8;
            let mut n = 0u32;
            for s in &self.basis[von..bis] {
                // Min und Max sind monoton: das Maximum über zwei Blöcke ist
                // das Maximum der beiden Blockmaxima. Deshalb ist die
                // Aggregation exakt und nicht genähert.
                lmin = lmin.min(s.lmin);
                lmax = lmax.max(s.lmax);
                rmin = rmin.min(s.rmin);
                rmax = rmax.max(s.rmax);
                // Der Effektivwert mittelt quadratisch, nicht linear.
                lq += f64::from(s.lrms) * f64::from(s.lrms);
                rq += f64::from(s.rrms) * f64::from(s.rrms);
                // Dieselbe Monotonie wie oben, nur schon quantisiert: das
                // Maximum zweier Kennlinien-Bytes ist das Byte des Maximums.
                tief = tief.max(s.tief);
                mitte = mitte.max(s.mitte);
                hoch = hoch.max(s.hoch);
                // Der stärkste Anschlag der Gruppe — dieselbe Monotonie.
                onset = onset.max(s.onset);
                n += 1;
            }
            let (lrms, rrms) = if n > 0 {
                let d = f64::from(n);
                ((lq / d).sqrt() as f32, (rq / d).sqrt() as f32)
            } else {
                (0.0, 0.0)
            };
            werte.push([
                quantisiere(lmin),
                quantisiere(lmax),
                quantisiere(rmin),
                quantisiere(rmax),
                quantisiere(lrms),
                quantisiere(rrms),
            ]);
            farben.push([tief, mitte, hoch]);
            onsets.push(onset);
        }

        Ausschnitt {
            abtastrate: self.abtastrate,
            frames_je_spalte: gewaehlt,
            von_frame: (g_von * gruppe) as u64 * u64::from(BASIS_FRAMES),
            spalten: werte,
            farben,
            onsets,
        }
    }

    /// Die Gruppen des absoluten Rasters, die `[b_von, b_bis)` berühren.
    fn gruppen(&self, b_von: usize, b_bis: usize, gruppe: usize) -> (usize, usize) {
        let alle = self.basis.len().div_ceil(gruppe.max(1));
        let g_von = b_von / gruppe.max(1);
        let g_bis = b_bis.div_ceil(gruppe.max(1)).min(alle).max(g_von);
        (g_von, g_bis)
    }

    /// Nur für Tests: die Zahl der gerechneten Basisspalten.
    #[cfg(test)]
    fn basis_spalten(&self) -> usize {
        self.basis.len()
    }
}

/// Ein aggregierter Zeitbereich, fertig zum Ausliefern.
#[derive(Debug)]
pub struct Ausschnitt {
    abtastrate: u32,
    frames_je_spalte: u32,
    von_frame: u64,
    spalten: Vec<[i8; BYTES_PRO_SPALTE]>,
    /// Je Spalte `[tief, mitte, hoch]`, gleich lang wie `spalten`.
    farben: Vec<[u8; super::farbe::BAENDER]>,
    /// Je Spalte der stärkste Anschlag, 0 heisst keiner.
    onsets: Vec<u8>,
}

impl Ausschnitt {
    /// Serialisiert binär — Little Endian, 32-Byte-Kopf, danach je Spalte sechs `i8`,
    /// mit `mit_farbe` zusätzlich drei `u8`.
    ///
    /// ```text
    /// Offset  0  u8[4]  magic = "HWP1"
    /// Offset  4  u16    version
    /// Offset  6  u16    flags   (Bit 0: drei Bänder, Bit 1: ein Onset)
    /// Offset  8  u32    sample_rate
    /// Offset 12  u32    frames_je_spalte
    /// Offset 16  u32    spalten
    /// Offset 20  u64    von_frame
    /// Offset 28  u32    reserved
    /// ```
    ///
    /// Ab Offset 32 je Spalte sechs vorzeichenbehaftete Byte
    /// `[lmin, lmax, rmin, rmax, lrms, rrms]` auf ±127, mit `mit_farbe`
    /// danach drei vorzeichenlose `[tief, mitte, hoch]` auf 0–255, mit
    /// `mit_onsets` zuletzt ein `u8` für den stärksten Anschlag der Spalte.
    /// Die Schrittweite je Spalte steht damit im Flag, nicht in der Anfrage.
    pub fn nach_bytes(&self, mit_farbe: bool, mit_onsets: bool) -> Vec<u8> {
        let je_spalte = bytes_pro_spalte(mit_farbe, mit_onsets);
        let mut aus = Vec::with_capacity(KOPF_BYTES + self.spalten.len() * je_spalte);
        aus.extend_from_slice(&MAGIC);
        aus.extend_from_slice(&VERSION.to_le_bytes());
        let flags =
            if mit_farbe { FLAG_FARBE } else { 0 } | if mit_onsets { FLAG_ONSETS } else { 0 };
        aus.extend_from_slice(&flags.to_le_bytes());
        aus.extend_from_slice(&self.abtastrate.to_le_bytes());
        aus.extend_from_slice(&self.frames_je_spalte.to_le_bytes());
        let anzahl = u32::try_from(self.spalten.len()).unwrap_or(u32::MAX);
        aus.extend_from_slice(&anzahl.to_le_bytes());
        aus.extend_from_slice(&self.von_frame.to_le_bytes());
        aus.extend_from_slice(&0u32.to_le_bytes()); // reserved
        debug_assert_eq!(aus.len(), KOPF_BYTES);
        for (i, s) in self.spalten.iter().enumerate() {
            for wert in s {
                aus.push(*wert as u8);
            }
            if mit_farbe {
                // Gleich lang gebaut; `get` statt Index, damit eine kürzere
                // Farbliste eine schwarze Spalte gibt und keinen Absturz.
                aus.extend_from_slice(&self.farben.get(i).copied().unwrap_or([0; 3]));
            }
            if mit_onsets {
                // Dieselbe Vorsicht: fehlt der Wert, ist es kein Anschlag.
                aus.push(self.onsets.get(i).copied().unwrap_or(0));
            }
        }
        aus
    }

    /// Nur fuer Tests: Kopf und Rumpf gehen an die Oberflaeche durch `nach_bytes`; im
    /// Programm liest die drei Zahlen niemand ein zweites Mal.
    #[cfg(test)]
    fn anzahl(&self) -> usize {
        self.spalten.len()
    }

    #[cfg(test)]
    fn frames_je_spalte(&self) -> u32 {
        self.frames_je_spalte
    }

    #[cfg(test)]
    fn von_frame(&self) -> u64 {
        self.von_frame
    }

    /// Nur für Tests: die sechs Werte einer Spalte.
    #[cfg(test)]
    fn spalte(&self, index: usize) -> [i8; BYTES_PRO_SPALTE] {
        self.spalten
            .get(index)
            .copied()
            .unwrap_or([0; BYTES_PRO_SPALTE])
    }

    /// Nur für Tests: die drei Bandwerte einer Spalte.
    #[cfg(test)]
    fn farbe(&self, index: usize) -> [u8; super::farbe::BAENDER] {
        self.farben.get(index).copied().unwrap_or([0; 3])
    }

    /// Nur für Tests: der Onset-Wert einer Spalte.
    #[cfg(test)]
    fn onset(&self, index: usize) -> u8 {
        self.onsets.get(index).copied().unwrap_or(0)
    }
}

/// Rechnet Sekunden auf einen Frame-Index. Negatives wird zu 0.
#[cfg(test)]
fn sekunden_zu_frame(sekunden: f64, fs: f64) -> u64 {
    if !sekunden.is_finite() || sekunden <= 0.0 {
        return 0;
    }
    let f = (sekunden * fs).floor();
    if f >= u64::MAX as f64 {
        u64::MAX
    } else {
        f as u64
    }
}

/// Legt einen linearen Wert auf die Kennlinie und behält sein Vorzeichen.
///
/// Der Betrag geht durch dieselbe 48-dB-Kennlinie wie die Miniatur
/// ([`db_anteil`]), nur auf ±127 statt 0…255 — ein `i8` trägt Vorzeichen und
/// Betrag in einem Byte, und die Detailwelle braucht beides.
fn quantisiere(wert: f32) -> i8 {
    if !wert.is_finite() || wert == 0.0 {
        return 0;
    }
    let betrag = (db_anteil(wert.abs()) * 127.0).round() as i32;
    let betrag = betrag.clamp(0, 127) as i8;
    if wert < 0.0 { -betrag } else { betrag }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Stereo-Puffer aus einer Funktion über den Frame-Index.
    fn puffer(frames: usize, f: impl Fn(usize) -> (f32, f32)) -> TrackPuffer {
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let (l, r) = f(n);
            pcm.push(l);
            pcm.push(r);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 44_100, frames)
    }

    /// Der Wert, den die Kennlinie einem Betrag zuweist.
    fn q(betrag: f32) -> i8 {
        quantisiere(betrag)
    }

    /// (1) Ein Rechteck ±0,5 muss in jeder Spalte oben und unten anschlagen.
    ///
    /// Der Test steht am Anfang, weil er die ganze Kette prüft: Vorzeichen,
    /// Kennlinie und die Trennung von Minimum und Maximum. Ein Format, das
    /// nur den Betrag trüge, gäbe hier zweimal denselben Wert.
    #[test]
    fn rechteck_schlaegt_nach_oben_und_unten_gleich_weit_aus() {
        let p = Pyramide::rechne(&puffer(4096, |n| {
            let x = if n % 2 == 0 { 0.5 } else { -0.5 };
            (x, -x)
        }));
        let a = p.ausschnitt(0.0, 1.0, 4096);
        assert_eq!(a.frames_je_spalte(), BASIS_FRAMES, "feinste Stufe erwartet");
        assert_eq!(a.anzahl(), 64, "4096 / 64 Frames je Spalte");

        let erwartet = q(0.5);
        assert_eq!(erwartet, 111, "0,5 liegt bei -6,02 dBFS auf der Kennlinie");
        for i in 0..a.anzahl() {
            let s = a.spalte(i);
            assert_eq!(s[0], -erwartet, "lmin in Spalte {i}");
            assert_eq!(s[1], erwartet, "lmax in Spalte {i}");
            assert_eq!(s[2], -erwartet, "rmin in Spalte {i}");
            assert_eq!(s[3], erwartet, "rmax in Spalte {i}");
            // Der Effektivwert eines Rechtecks ist sein Betrag.
            assert_eq!(s[4], erwartet, "lrms in Spalte {i}");
        }
    }

    /// (2) Die Aggregation 64 → 512 ergibt dasselbe wie eine Rechnung
    /// direkt über 512 Frames.
    ///
    /// Das ist die Zusicherung, auf der das ganze Modul steht: Wäre sie falsch, müsste
    /// jede Zoomstufe eigens gerechnet und vorgehalten werden.
    #[test]
    fn aggregation_ist_exakt_und_nicht_genaehert() {
        let frames = 4096;
        // Wechselnde Amplitude, damit sich die Blöcke unterscheiden. Bei
        // einem gleichförmigen Signal bestünde der Test auch dann, wenn die
        // Aggregation nur den ersten Block zurückgäbe.
        let welle = |n: usize| {
            let amp = 0.05 + 0.9 * (n as f32 / frames as f32);
            let x = (std::f32::consts::TAU * 300.0 * n as f32 / 44_100.0).sin() * amp;
            (x, x * 0.5)
        };
        let p = Pyramide::rechne(&puffer(frames, welle));

        // spalten = 10 zwingt auf 512: bei 64 Frames wären es 64 Spalten.
        let a = p.ausschnitt(0.0, 1.0, 10);
        assert_eq!(a.frames_je_spalte(), 512, "Stufe 512 erwartet");
        assert_eq!(a.anzahl(), 8);

        for spalte in 0..8 {
            let mut lmin = 0.0f32;
            let mut lmax = 0.0f32;
            for n in spalte * 512..(spalte + 1) * 512 {
                let (l, _) = welle(n);
                lmin = lmin.min(l);
                lmax = lmax.max(l);
            }
            let s = a.spalte(spalte);
            assert_eq!(s[0], quantisiere(lmin), "lmin in Spalte {spalte}");
            assert_eq!(s[1], quantisiere(lmax), "lmax in Spalte {spalte}");
        }
    }

    /// (3) Der Effektivwert eines Vollausschlag-Sinus liegt bei 1/√2.
    ///
    /// Die Frequenz ist so gewählt, dass genau eine Periode auf 64 Frames
    /// fällt: sonst schwankte der Effektivwert von Spalte zu Spalte, und
    /// die Toleranz von einem Quantum sagte nichts mehr.
    #[test]
    fn effektivwert_eines_sinus_liegt_bei_eins_durch_wurzel_zwei() {
        let frames = 4096;
        let p = Pyramide::rechne(&puffer(frames, |n| {
            let x = (std::f32::consts::TAU * n as f32 / BASIS_FRAMES as f32).sin();
            (x, x)
        }));
        let a = p.ausschnitt(0.0, 1.0, 4096);
        let soll = q(std::f32::consts::FRAC_1_SQRT_2);
        assert_eq!(soll, 119, "1/sqrt(2) liegt bei -3,01 dBFS");
        for i in 0..a.anzahl() {
            let s = a.spalte(i);
            assert!(
                (s[4] as i32 - soll as i32).abs() <= 1,
                "lrms in Spalte {i} war {}, erwartet {soll} +-1",
                s[4]
            );
            assert!(s[4] > 0, "der Effektivwert ist vorzeichenlos positiv");
        }
    }
    /// Der Ausschnitt hängt nicht davon ab, wie weit man aufgezogen hat.
    ///
    /// Ohne das absolute Raster wanderte die Welle beim Scrollen: Derselbe
    /// Takt sähe in zwei Ansichten verschieden aus, und keine der beiden
    /// wäre falsch — das ist die schlimmste Sorte Fehler.
    #[test]
    fn dieselbe_stelle_ergibt_dieselben_zahlen() {
        let frames = 44_100 * 4;
        let p = Pyramide::rechne(&puffer(frames, |n| {
            let x = (std::f32::consts::TAU * 220.0 * n as f32 / 44_100.0).sin()
                * (0.2 + 0.7 * (n as f32 / frames as f32));
            (x, -x)
        }));

        let breit = p.ausschnitt(0.0, 4.0, 400);
        let eng = p.ausschnitt(1.0, 2.0, 100);
        assert_eq!(
            breit.frames_je_spalte(),
            eng.frames_je_spalte(),
            "beide Anfragen landen auf derselben Stufe"
        );

        let je = u64::from(eng.frames_je_spalte());
        let versatz = ((eng.von_frame() - breit.von_frame()) / je) as usize;
        assert!(eng.anzahl() > 8, "der enge Ausschnitt muss Spalten haben");
        for i in 0..eng.anzahl() {
            assert_eq!(
                eng.spalte(i),
                breit.spalte(versatz + i),
                "Spalte {i} des engen Ausschnitts"
            );
        }
    }

    #[test]
    fn kopf_ist_richtig_aufgebaut() {
        let p = Pyramide::rechne(&puffer(1000, |_| (1.0, 1.0)));
        assert_eq!(p.basis_spalten(), 16, "1000 / 64 aufgerundet");
        let a = p.ausschnitt(0.0, 1.0, 4096);
        let b = a.nach_bytes(false, false);

        assert_eq!(&b[0..4], &MAGIC);
        assert_eq!(u16::from_le_bytes([b[4], b[5]]), VERSION);
        assert_eq!(
            u16::from_le_bytes([b[6], b[7]]),
            0,
            "ohne Farbe keine Flags"
        );
        assert_eq!(u32::from_le_bytes([b[8], b[9], b[10], b[11]]), 44_100);
        assert_eq!(
            u32::from_le_bytes([b[12], b[13], b[14], b[15]]),
            BASIS_FRAMES
        );
        assert_eq!(u32::from_le_bytes([b[16], b[17], b[18], b[19]]), 16);
        assert_eq!(
            u64::from_le_bytes([b[20], b[21], b[22], b[23], b[24], b[25], b[26], b[27]]),
            0
        );
        assert_eq!(b.len(), KOPF_BYTES + 16 * BYTES_PRO_SPALTE);
        assert_eq!(b[KOPF_BYTES + 1] as i8, 127, "lmax ist Vollausschlag");
    }

    #[test]
    fn leerer_track_ergibt_leeren_ausschnitt() {
        let p = Pyramide::rechne(&puffer(0, |_| (0.0, 0.0)));
        let a = p.ausschnitt(0.0, 1.0, 100);
        assert_eq!(a.anzahl(), 0);
        assert_eq!(a.nach_bytes(false, false).len(), KOPF_BYTES);
        assert_eq!(
            a.nach_bytes(true, false).len(),
            KOPF_BYTES,
            "ohne Spalten gibt es auch keine Farbbytes"
        );
    }

    /// Das Format, auf das die Oberfläche liest: neun Byte je Spalte, die
    /// Farbe an +6, +7, +8, und Bit 0 der Flags gesetzt.
    ///
    /// Ein Serialisierer, der die Farbe immer schriebe, bräche jeden alten Leser und
    /// käme sonst durch.
    #[test]
    fn mit_farbe_stehen_drei_baender_hinter_jeder_spalte() {
        // Ein 1-kHz-Ton: laut genug für Bytes über null und eindeutig in der
        // Mitte. Stille ergäbe drei Nullen, und der Test bestünde auch dann,
        // wenn die Farbe nie berechnet würde.
        let p = Pyramide::rechne(&puffer(44_100, |n| {
            let x = (std::f32::consts::TAU * 1000.0 * n as f32 / 44_100.0).sin() * 0.8;
            (x, x)
        }));
        let a = p.ausschnitt(0.0, 1.0, 8192);
        let n = a.anzahl();
        assert!(n > 0);

        let mit = a.nach_bytes(true, false);
        let ohne = a.nach_bytes(false, false);

        assert_eq!(u16::from_le_bytes([mit[6], mit[7]]), FLAG_FARBE);
        assert_eq!(u16::from_le_bytes([ohne[6], ohne[7]]), 0);
        assert_eq!(mit.len(), KOPF_BYTES + n * bytes_pro_spalte(true, false));
        assert_eq!(ohne.len(), KOPF_BYTES + n * BYTES_PRO_SPALTE);
        assert_eq!(
            bytes_pro_spalte(true, false),
            9,
            "sechs Hüllkurve, drei Farbe"
        );

        for i in 0..n {
            let m = KOPF_BYTES + i * bytes_pro_spalte(true, false);
            let o = KOPF_BYTES + i * BYTES_PRO_SPALTE;
            assert_eq!(
                &mit[m..m + BYTES_PRO_SPALTE],
                &ohne[o..o + BYTES_PRO_SPALTE],
                "Spalte {i}: die Hüllkurve darf sich durch die Farbe nicht ändern"
            );
            assert_eq!(
                &mit[m + BYTES_PRO_SPALTE..m + bytes_pro_spalte(true, false)],
                &a.farbe(i)[..],
                "Spalte {i}: Farbe an +6, +7, +8"
            );
        }

        // Der Inhalt, nicht nur die Länge: 1 kHz gehört ins mittlere Band.
        let laut = (0..n).max_by_key(|&i| a.farbe(i)[1]).unwrap_or(0);
        let f = a.farbe(laut);
        assert!(
            f[1] > f[0] && f[1] > f[2],
            "1 kHz: tief {}, mitte {}, hoch {}",
            f[0],
            f[1],
            f[2]
        );
    }

    /// Die gröbere Stufe trägt das Maximum der feineren — auch in der Farbe.
    ///
    /// Darauf beruht die Zusage, dass die Aggregation exakt bleibt, obwohl die Bänder
    /// schon quantisiert im Speicher liegen.
    #[test]
    fn die_farbe_aggregiert_als_maximum() {
        // Erste Hälfte still, zweite laut: Die grobe Stufe muss den lauten
        // Wert zeigen, nicht einen Mittelwert. Gegen einen Dauerton bestünde
        // der Test auch dann, wenn gemittelt würde.
        let frames = 44_100;
        let p = Pyramide::rechne(&puffer(frames, |n| {
            if n < frames / 2 {
                (0.0, 0.0)
            } else {
                let x = (std::f32::consts::TAU * 1000.0 * n as f32 / 44_100.0).sin() * 0.8;
                (x, x)
            }
        }));

        let fein = p.ausschnitt(0.0, 1.0, 8192);
        let grob = p.ausschnitt(0.0, 1.0, 100);
        assert!(
            grob.frames_je_spalte() > fein.frames_je_spalte(),
            "die Probe braucht zwei verschiedene Stufen"
        );
        let gruppe = (grob.frames_je_spalte() / fein.frames_je_spalte()) as usize;

        for g in 0..grob.anzahl() {
            for band in 0..super::super::farbe::BAENDER {
                let erwartet = (g * gruppe..((g + 1) * gruppe).min(fein.anzahl()))
                    .map(|i| fein.farbe(i)[band])
                    .max()
                    .unwrap_or(0);
                assert_eq!(
                    grob.farbe(g)[band],
                    erwartet,
                    "Gruppe {g}, Band {band}: grob {} vs. Maximum der feinen {erwartet}",
                    grob.farbe(g)[band]
                );
            }
        }
    }

    // ── Die Onset-Bytes

    /// Ein Klicktrack: alle 0,46875 s ein Kick (128 BPM).
    fn klicktrack(sekunden: f64) -> TrackPuffer {
        let fs = 44_100.0f64;
        let n = (sekunden * fs) as usize;
        let abstand = fs * 60.0 / 128.0;
        let mut mono = vec![0.0f32; n];
        let mut i = 0.0f64;
        while (i * abstand) < n as f64 {
            let start = (i * abstand).round() as usize;
            for k in 0..(fs as usize / 4) {
                if start + k >= n {
                    break;
                }
                let t = k as f32 / fs as f32;
                let huelle = (-t * 28.0).exp();
                let hoehe = 150.0 * (-t * 40.0).exp() + 45.0;
                mono[start + k] += (std::f32::consts::TAU * hoehe * t).sin() * huelle;
            }
            i += 1.0;
        }
        puffer(n, |k| (mono[k], mono[k]))
    }

    /// Die vier Flag-Kombinationen und ihre Schrittweiten.
    ///
    /// Die Kontrolle steckt im Test selbst: Die ersten sechs Byte jeder
    /// Spalte müssen in allen vier Fassungen identisch sein. Ein
    /// Serialisierer, der die Reihenfolge vertauschte, käme sonst durch.
    #[test]
    fn die_vier_flag_kombinationen_haben_die_richtige_schrittweite() {
        let p = Pyramide::rechne(&klicktrack(4.0));
        let a = p.ausschnitt(0.0, 4.0, 200);
        let n = a.anzahl();
        assert!(n > 10, "{n} Spalten - die Probe braucht mehr");

        let faelle = [
            (false, false, 0u16, 6usize),
            (true, false, FLAG_FARBE, 9),
            (false, true, FLAG_ONSETS, 7),
            (true, true, FLAG_FARBE | FLAG_ONSETS, 10),
        ];
        let ohne = a.nach_bytes(false, false);
        for (farbe, onsets, flags, schritt) in faelle {
            let b = a.nach_bytes(farbe, onsets);
            assert_eq!(
                u16::from_le_bytes([b[6], b[7]]),
                flags,
                "Flags bei farbe={farbe} onsets={onsets}"
            );
            assert_eq!(bytes_pro_spalte(farbe, onsets), schritt);
            assert_eq!(
                b.len(),
                KOPF_BYTES + n * schritt,
                "Laenge bei farbe={farbe} onsets={onsets}"
            );
            for c in 0..n {
                assert_eq!(
                    &b[KOPF_BYTES + c * schritt..KOPF_BYTES + c * schritt + 6],
                    &ohne[KOPF_BYTES + c * 6..KOPF_BYTES + c * 6 + 6],
                    "Huellkurve der Spalte {c} bei farbe={farbe} onsets={onsets}"
                );
            }
        }
    }

    #[test]
    fn das_onset_byte_steht_hinter_der_farbe() {
        let p = Pyramide::rechne(&klicktrack(4.0));
        let a = p.ausschnitt(0.0, 4.0, 200);
        let mit = a.nach_bytes(true, true);
        let nur = a.nach_bytes(false, true);
        for c in 0..a.anzahl() {
            assert_eq!(
                mit[KOPF_BYTES + c * 10 + 9],
                a.onset(c),
                "Spalte {c} mit Farbe"
            );
            assert_eq!(
                nur[KOPF_BYTES + c * 7 + 6],
                a.onset(c),
                "Spalte {c} ohne Farbe"
            );
        }
        // Ohne das Flag steht das Byte nirgends — sonst wäre die
        // Rückwärtsverträglichkeit eine Behauptung.
        assert_eq!(a.nach_bytes(true, false).len(), KOPF_BYTES + a.anzahl() * 9);
    }

    #[test]
    fn ein_klicktrack_setzt_die_onset_bytes_an_die_klicks() {
        // 128 BPM: alle 20671,875 Frames ein Klick, also alle 323 Basisspalten.
        let p = Pyramide::rechne(&klicktrack(4.0));
        let a = p.ausschnitt(0.0, 4.0, 8192);
        assert_eq!(a.frames_je_spalte(), BASIS_FRAMES, "feinste Stufe erwartet");

        let gesetzt: Vec<usize> = (0..a.anzahl()).filter(|&i| a.onset(i) > 0).collect();
        // In 4 s stehen 8,5 Klicks, also 9 Anschläge (der bei Frame 0 zählt).
        assert_eq!(gesetzt.len(), 9, "gesetzte Spalten: {gesetzt:?}");

        let je_klick = 20_671.875 / f64::from(BASIS_FRAMES);
        for (k, &i) in gesetzt.iter().enumerate() {
            let soll = k as f64 * je_klick;
            assert!(
                (i as f64 - soll).abs() <= 16.0,
                "Klick {k}: Spalte {i} statt {soll:.1} (16 Spalten sind 23 ms)"
            );
        }
        // Und die Kontrolle: der Rest ist wirklich 0, nicht bloss klein.
        assert_eq!(
            a.anzahl() - gesetzt.len(),
            (0..a.anzahl()).filter(|&i| a.onset(i) == 0).count()
        );
    }

    #[test]
    fn ein_dauerton_setzt_kein_onset_byte() {
        // Die Kontrolle zum Klicktrack: dieselbe Rechnung, ein Signal ohne
        // Anschläge. Nach dem Einschwingen darf keine Spalte etwas tragen.
        let p = Pyramide::rechne(&puffer(3 * 44_100, |n| {
            let x = (std::f32::consts::TAU * 440.0 * n as f32 / 44_100.0).sin() * 0.5;
            (x, x)
        }));
        let a = p.ausschnitt(0.0, 3.0, 8192);
        let spaet: Vec<usize> = (0..a.anzahl())
            .filter(|&i| a.onset(i) > 0 && i > 200)
            .collect();
        assert!(spaet.is_empty(), "Anschlaege in einem Dauerton: {spaet:?}");
    }

    #[test]
    fn die_onsets_aggregieren_als_maximum() {
        let p = Pyramide::rechne(&klicktrack(6.0));
        let fein = p.ausschnitt(0.0, 6.0, 8192);
        let grob = p.ausschnitt(0.0, 6.0, 100);
        assert!(
            grob.frames_je_spalte() > fein.frames_je_spalte(),
            "die Probe braucht zwei verschiedene Stufen"
        );
        let gruppe = (grob.frames_je_spalte() / fein.frames_je_spalte()) as usize;
        let mut getroffen = 0;
        for g in 0..grob.anzahl() {
            let erwartet = (g * gruppe..((g + 1) * gruppe).min(fein.anzahl()))
                .map(|i| fein.onset(i))
                .max()
                .unwrap_or(0);
            assert_eq!(grob.onset(g), erwartet, "Gruppe {g}");
            if erwartet > 0 {
                getroffen += 1;
            }
        }
        // Ohne diese Zeile bestünde der Test auch über lauter Nullen.
        assert!(getroffen >= 10, "nur {getroffen} Gruppen mit Anschlag");
    }

    /// Ein Stereo-Signal mit getrennten Inhalten links und rechts: links Bass mit einer
    /// Hi-Hat-artigen Hoehe, die alle 3000 Frames an- und ausgeht, rechts eine Mitte mit
    /// eigener Huellkurve. So tragen alle drei Baender und beide Kanaele.
    fn signal_b(frames: usize) -> TrackPuffer {
        use std::f32::consts::TAU;
        puffer(frames, |n| {
            let t = n as f32 / 44_100.0;
            let hoehe = if (n / 3_000) % 2 == 0 { 0.25 } else { 0.0 };
            let l = 0.6 * (TAU * 90.0 * t).sin() + hoehe * (TAU * 6_000.0 * t).sin();
            let huelle = ((n % 7_000) as f32 / 7_000.0).min(1.0);
            let r = 0.4 * huelle * (TAU * 1_200.0 * t).sin();
            (l, r)
        })
    }

    /// - Farben: `band_spitzen(p, 128)` ist Byte fuer Byte das Maximum zweier Nachbarn aus
    ///   `band_spitzen(p, 64)` - dasselbe gefilterte Signal, und `db_skala` steigt monoton.
    /// - Die Deckwelle HWF1 aus der HWP1-Basis (`hwp_gesamt_in_hwf_begrenzt`) traegt genau
    ///   diese Farben.
    /// - Ihre Spitze liegt auf dem 127er-Raster der HWP1 und weicht von einer direkt auf
    ///   255 Stufen quantisierten Spitze hoechstens um eine Stufe ab.
    #[test]
    fn stride_64_basis_liefert_die_stride_128_farben_exakt() {
        use super::super::farbe::band_spitzen;
        use super::super::waveform::db_skala;
        let mut groesste_abweichung = 0i32;
        let mut abweichende = 0usize;
        let mut buckets_gesamt = 0usize;
        for frames in [128 * 300, 128 * 300 + 37, 128 * 300 + 100] {
            let p = signal_b(frames);
            let b64 = band_spitzen(&p, 64).expect("lang genug");
            let b128 = band_spitzen(&p, 128).expect("lang genug");
            assert_eq!(b64.len(), frames.div_ceil(64));
            assert_eq!(b128.len(), frames.div_ceil(128));
            for (k, soll) in b128.iter().enumerate() {
                let a = b64[2 * k];
                let b = b64.get(2 * k + 1).copied().unwrap_or([0; 3]);
                for band in 0..3 {
                    assert_eq!(
                        soll[band],
                        a[band].max(b[band]),
                        "{frames} Frames, Bucket {k}, Band {band}"
                    );
                }
            }
            // Kontrolle des Masses: Die Farben sind nicht ueberall gleich - sonst
            // bestuende der Vergleich auch ueber einer konstanten Welle.
            assert!(
                b128.iter().any(|x| x[2] != b128[0][2]),
                "die Hoehe wechselt nicht"
            );

            let n64 = u32::try_from(frames.div_ceil(64)).unwrap();
            let hwp = Pyramide::rechne(&p)
                .ausschnitt_frames(0, frames as u64, n64, Some(BASIS_FRAMES))
                .nach_bytes(true, false);
            let mut nie = || false;
            let hwf = crate::ressourcen::wellenfenster::hwp_gesamt_in_hwf_begrenzt(
                &hwp,
                frames as u64,
                n64.div_ceil(2),
                &mut nie,
            )
            .expect("HWF1 aus HWP1");
            assert_eq!(hwf.stride, 128);
            assert_eq!(hwf.buckets as usize, b128.len());
            for (k, soll) in b128.iter().enumerate() {
                let zeile = &hwf.bytes[32 + 4 * k..32 + 4 * k + 4];
                assert_eq!(&zeile[1..4], &soll[..], "Farben der Deckwelle, Bucket {k}");
                let von = k * 128;
                let bis = (von + 128).min(frames);
                let mut spitze = 0.0f32;
                for i in von..bis {
                    let (l, r) = p.frame(i);
                    spitze = spitze.max(l.abs()).max(r.abs());
                }
                let direkt = i32::from(db_skala(spitze));
                let abw = (i32::from(zeile[0]) - direkt).abs();
                groesste_abweichung = groesste_abweichung.max(abw);
                abweichende += usize::from(abw != 0);
                buckets_gesamt += 1;
            }
        }
        println!(
            "Farben 64->128 exakt; Spitze HWP1->HWF1 gegen direkt: {abweichende} von \
             {buckets_gesamt} Buckets weichen ab, hoechstens {groesste_abweichung} Stufe(n) von 255"
        );
        assert!(
            groesste_abweichung <= 1,
            "die Spitze der Deckwelle weicht um {groesste_abweichung} Stufen ab"
        );
    }

    /// Aufruf: `cargo test --all messlauf -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn messlauf_kosten_eines_teilfensters() {
        use std::time::Instant;
        let frames = 524_288 + 2 * 22_050 + 2 * 4_096;
        let p = signal_b(frames);
        let mut beste = [f64::MAX; 4];
        let mut ohne_beste = f64::MAX;
        for _ in 0..3 {
            let t = Instant::now();
            let ganz = Pyramide::rechne(&p);
            let t_ganz = t.elapsed().as_secs_f64() * 1e3;
            assert_eq!(ganz.basis.len(), frames.div_ceil(64));
            let t = Instant::now();
            let ohne = Pyramide::rechne_mit(&p, false);
            ohne_beste = ohne_beste.min(t.elapsed().as_secs_f64() * 1e3);
            assert_eq!(ohne.basis.len(), ganz.basis.len());
            let t = Instant::now();
            let farbe64 = super::super::farbe::band_spitzen(&p, 64).expect("Farbe");
            let t_farbe64 = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let farbe128 = super::super::farbe::band_spitzen(&p, 128).expect("Farbe");
            let t_farbe128 = t.elapsed().as_secs_f64() * 1e3;
            let t = Instant::now();
            let anschlaege = super::super::onset::spitzen(&super::super::onset::berechne(&p));
            let t_onset = t.elapsed().as_secs_f64() * 1e3;
            assert!(farbe64.len() > farbe128.len());
            let _ = anschlaege.len();
            for (b, w) in beste
                .iter_mut()
                .zip([t_ganz, t_farbe64, t_farbe128, t_onset])
            {
                *b = b.min(w);
            }
        }
        println!(
            "Messlauf ({frames} Frames): Pyramide gesamt {:.1} ms | Farbfilter Stride 64 \
             {:.1} ms | Farbfilter Stride 128 {:.1} ms | Anschlaege {:.1} ms | Huellkurve und Rest \
             {:.1} ms",
            beste[0],
            beste[1],
            beste[2],
            beste[3],
            (beste[0] - beste[1] - beste[3]).max(0.0)
        );
        println!("Messlauf, Pyramide ohne Anschlaege {ohne_beste:.1} ms");
    }

    /// Eine Anfrage ohne `mit_onsets` bekommt aus [`Pyramide::rechne_mit`] mit `false` Byte für Byte, was sie aus
    /// der vollen Rechnung bekam — Hüllkurve und Farben, auf jeder Stufe. Kontrolle: Mit Anschlägen ausgeliefert
    /// unterscheiden sich die beiden (die Klicks tragen Onset-Bytes über null, die gesparte Fassung nur Nullen);
    /// sonst prüfte der Vergleich nichts.
    #[test]
    fn ohne_anschlaege_bleiben_die_bytes_gleich() {
        let p = klicktrack(4.0);
        let voll = Pyramide::rechne(&p);
        let ohne = Pyramide::rechne_mit(&p, false);
        for stufe in [None, Some(64), Some(512)] {
            let a = voll.ausschnitt_frames(0, p.frames() as u64, 800, stufe);
            let b = ohne.ausschnitt_frames(0, p.frames() as u64, 800, stufe);
            for farbe in [false, true] {
                assert_eq!(
                    a.nach_bytes(farbe, false),
                    b.nach_bytes(farbe, false),
                    "{stufe:?} {farbe}"
                );
            }
            assert_ne!(
                a.nach_bytes(true, true),
                b.nach_bytes(true, true),
                "Kontrolle {stufe:?}"
            );
        }
        assert!(voll.basis.iter().any(|s| s.onset > 0));
        assert!(ohne.basis.iter().all(|s| s.onset == 0));
    }
}
