//! Das Bild des Live-Abgriffs: Aus den jüngsten Frames einer Quelle werden Pegel, Spektrum, Schwingung, Stereobild und Hülle, dazu die
//! Zeit im Plan und die Rechenwerte des Geräts — ein fester Block von [`BILD_BYTES`] Byte, little endian.
//!
//! Analyse-Pfad. Gerechnet wird auf dem Faden `hades-abgriff`, nie im Callback.
//!
//! Die Hülle hat eine Zeit, kein Alter. Sie schließt an die letzte an, und ihr Ende steht auf einem Tick des Plans.

use std::f64::consts::TAU;

use super::super::effektfolge::{Kettenplatz, MAX_KANAL_EFFEKTE};
use super::Rechenwerte;
use super::uhrwerk::Zeit;
use crate::analyze::fft::{fft, hann};
use crate::projekt::zeit::PPQ;

pub const BILD_BYTES: usize = 1720;
pub const BAENDER: usize = 160;
pub const PUNKTE: usize = 512;
pub const PAARE: usize = 256;
pub const SCHEIBEN: usize = 32;
const FASSUNG: u8 = 7;
pub const MERKER_SIGNAL: u8 = 1;
pub const MERKER_GEWUENSCHT: u8 = 2;
pub const MERKER_INNEN: u8 = 4;

const AB_PEGEL: usize = 16;
const AB_SPEKTRUM: usize = 32;
const AB_SCHWINGUNG: usize = AB_SPEKTRUM + BAENDER;
const AB_PAARE: usize = AB_SCHWINGUNG + PUNKTE;
const AB_HUELLE: usize = AB_PAARE + 2 * PAARE;
const AB_BETRAEGE: usize = AB_HUELLE + 2 * SCHEIBEN;
/// Tick, Tempo und Dauer der Hülle.
const AB_ZEIT: usize = AB_BETRAEGE + 2 * 4;
const AB_WELLE: usize = AB_ZEIT + 8 + 2 * 4;
const AB_INNEN: usize = AB_WELLE + 2 * 4 * SCHEIBEN;
const AB_QUELLE: usize = AB_INNEN + 7 * 4;
const AB_GERAET: usize = AB_QUELLE + 4;
const AB_EIGEN: usize = AB_GERAET + 8;
const AB_KETTE: usize = AB_EIGEN + 3 * 4;
/// Der Tick der Innenwerte.
const AB_INNENTICK: usize = AB_KETTE + 4 + 12 * MAX_KANAL_EFFEKTE;
const _: () = assert!(AB_ZEIT == 1288 && AB_EIGEN == 1600 && AB_KETTE == 1612);
const _: () = assert!(AB_INNENTICK == 1712 && AB_INNENTICK + 8 == BILD_BYTES);

pub type Bytefolge = [u8; BILD_BYTES];

/// Der Wert der Pegelfelder bei Stille, in dBFS.
const STILL_DB: f32 = -120.0;
/// Die Null der Bandskala, in dBFS.
const BAND_NULL_DB: f64 = -96.0;
/// Ab welcher Spitze „Signal vorhanden“ gilt: −96 dBFS, dieselbe Grenze wie die Bandskala.
const SIGNAL_AB: f32 = 1.585e-5;

const TIEFSTE_HZ: f64 = 20.0;
const HOECHSTE_HZ: f64 = 20_000.0;

/// Frames, die ein Spektrum ansieht (Hann).
const FENSTER: usize = 4096;
/// Länge der Transformation: das Fenster und noch einmal so viele Nullen.
///
/// Die Nullen erfinden nichts, sie legen nur zwischen je zwei Zeilen eine weitere. Ein Ton zwischen zwei Zeilen stünde
/// sonst bis zu 1,42 dB zu tief (Hann), mit halbem Zeilenabstand sind es höchstens 0,35 dB — weniger als eine Stufe des
/// Bildes —, und zwischen den Zeilen der tiefen Bänder liegt die Hauptkeule fein genug, um glatt gezeichnet zu werden.
const FFT_LAENGE: usize = 2 * FENSTER;

/// Bei 192 kHz sind es 170 ms; gebraucht werden höchstens 101 (siehe [`Rechner::neu`]).
const VERLAUF_FRAMES: usize = 32_768;

/// Über welche Zeit Spitze und Effektivwert gehen: der Abstand zweier Bilder bei der kleinsten Bildrate. So fällt bei
/// keiner Rate eine Spitze zwischen zwei Bilder.
const PEGEL_S: f64 = 1.0 / 15.0;

/// Die Fensterlängen der Schwingung in Millisekunden. Zweierschritte: Die kürzeste, die zwei Perioden fasst, zeigt nie
/// mehr als vier.
const FENSTER_MS: [f64; 5] = [2.5, 5.0, 10.0, 20.0, 40.0];
/// So lange muss ein kürzeres Fenster genügen, bevor es gilt (Sekunden). Länger wird sofort: Zwischen zwei Schlägen
/// eines Basses soll die Zeitachse nicht springen.
const KUERZEN_NACH_S: f64 = 0.5;
/// Die längste Periode, nach der gesucht wird, in Sekunden (40 Hz).
const PERIODE_MAX_S: f64 = 0.025;
/// Wie weit der Beginn zurückgesucht wird, in Perioden: etwas mehr als eine, damit die richtige Stelle dabei ist.
const SUCHWEITE: f64 = 1.25;
/// Ein Ton gilt als stark, wenn er höchstens so weit unter dem stärksten liegt, in dB.
const STARK_DB: f64 = 18.0;
/// Bis hierher wird nach dem tiefsten starken Ton gesucht.
const TON_BIS_HZ: f64 = 5_000.0;
/// So viel ähnlicher muss ein älterer Durchgang dem letzten Bild sehen, um den jüngeren zu schlagen. Zwei Durchgänge im
/// Abstand einer Periode sind gleich gut.
const VORSPRUNG: f64 = 0.002;
/// In wie viele Strecken eine Schwingung zerfällt, wenn zwei verglichen werden.
const GROB: usize = 64;

/// So oft je Sekunde wird das Spektrum höchstens neu gerechnet. Bei sechzig Bildern ist es damit jedes zweite: Die
/// Transformation ist das Teuerste am Bild, und ihr Fenster rückt in einem Bild nur ein Fünftel weiter.
const SPEKTREN_JE_S: f64 = 40.0;

/// Jeder wievielte Frame ein Paar des Stereobilds wird.
const PAAR_ABSTAND: usize = 8;

/// Feine Scheiben je Sekunde. Bei 15, 30 und 60 Bildern werden acht, vier und zwei davon eine Scheibe der Hülle.
const FEIN_JE_S: u64 = 3_840;
/// So viel deckt eine Hülle höchstens ab: 1/15 s, in feinen Scheiben.
const HUELLE_MAX: u64 = FEIN_JE_S / 15;
/// So weit darf sie hinter dem jüngsten Frame enden: 1/30 s, in feinen Scheiben.
const RUECKSTAND_MAX: u64 = FEIN_JE_S / 30;
const FEINE: usize = (HUELLE_MAX + RUECKSTAND_MAX) as usize;

/// Die jüngsten Frames einer Quelle, ein Ring fester Länge. Sein Speicher entsteht mit dem ersten Frame.
#[derive(Debug)]
pub struct Verlauf {
    frames: Vec<[f32; 2]>,
    /// Wohin der nächste Frame geht.
    kopf: usize,
    /// Wie viele Frames je ankamen; daran sieht der Rechenfaden, ob es Neues gibt.
    gesamt: u64,
    /// `gesamt` beim letzten Leeren.
    anfang: u64,
}

impl Verlauf {
    pub fn neu() -> Self {
        Self {
            frames: Vec::new(),
            kopf: 0,
            gesamt: 0,
            anfang: 0,
        }
    }

    /// Nimmt verschachtelte Stereowerte auf, nur ganze Frames. Ein nicht endlicher Wert zählt als null.
    pub fn nimm(&mut self, verschachtelt: &[f32]) {
        let endlich = |x: f32| if x.is_finite() { x } else { 0.0 };
        if self.frames.is_empty() {
            self.frames.resize(VERLAUF_FRAMES, [0.0; 2]);
        }
        let (frames, _) = verschachtelt.as_chunks::<2>();
        for &[links, rechts] in frames {
            if let Some(platz) = self.frames.get_mut(self.kopf) {
                *platz = [endlich(links), endlich(rechts)];
            }
            self.kopf = (self.kopf + 1) % VERLAUF_FRAMES;
        }
        self.gesamt += frames.len() as u64;
    }

    /// Vergisst den Inhalt; gezählt wird weiter.
    pub fn leere(&mut self) {
        self.frames.fill([0.0; 2]);
        self.anfang = self.gesamt;
    }

    pub fn gesamt(&self) -> u64 {
        self.gesamt
    }

    pub fn anfang(&self) -> u64 {
        self.anfang
    }

    /// Die letzten `anzahl` Frames, der jüngste zuletzt.
    pub fn letzte(&self, anzahl: usize, ziel: &mut Vec<[f32; 2]>) {
        let anzahl = anzahl.min(self.frames.len());
        let (juengere, aeltere) = self.frames.split_at(self.kopf);
        let aus_aelteren = anzahl.saturating_sub(juengere.len());
        ziel.clear();
        ziel.extend_from_slice(&aeltere[aeltere.len() - aus_aelteren..]);
        ziel.extend_from_slice(&juengere[juengere.len() - (anzahl - aus_aelteren)..]);
    }
}

/// Wann der jüngste Frame eines Verlaufs gespielt wird.
#[derive(Debug, Clone, Copy)]
pub struct Augenblick {
    /// Auf der Uhr des Geräts, in Sekunden; NaN: unbekannt.
    pub geraet_s: f64,
    /// Auf dem Plan seiner Zeitlinie, solange sie läuft.
    pub plan: Option<Zeit>,
}

impl Augenblick {
    pub const UNBEKANNT: Self = Self {
        geraet_s: f64::NAN,
        plan: None,
    };
}

/// Tal und Spitze der Mitte in feinen Scheiben, die jüngste Zehntelsekunde einer Quelle.
///
/// Die Scheiben liegen fest in der Zeit, nicht im Bild. Darum kann jede Verbindung daraus genau das zusammenlegen, was
/// seit ihrem letzten Bild dazukam — auch neben einem eiligeren Zuschauer und nach einem ausgefallenen Bild.
#[derive(Debug, Clone, Copy)]
pub struct Feinspur {
    fertig: u64,
    /// Die erste, die ganz zur Quelle gehört.
    anfang: u64,
    /// Der jüngste Frame, in Scheiben gezählt, und wann er gespielt wird.
    ende: f64,
    wann: Augenblick,
    scheiben: [[f32; 2]; FEINE],
}

impl Feinspur {
    pub const LEER: Self = Self {
        fertig: 0,
        anfang: 0,
        ende: 0.0,
        wann: Augenblick::UNBEKANNT,
        scheiben: [[0.0; 2]; FEINE],
    };

    /// Schreibt die Hülle einer Verbindung, deren letzte bis `gezeigt` reichte (0: noch keine), samt ihrer Zeit. Zurück
    /// kommt, bis wohin die neue reicht. Was vor dem Anfang der Quelle liegt, gehört nicht dazu.
    pub fn huelle(&self, bild: &mut Bytefolge, gezeigt: f64, bilder: u32) -> f64 {
        let fertig = self.fertig as f64;
        // Weiter als die Quelle zählt.
        let gezeigt = if gezeigt > fertig { 0.0 } else { gezeigt };
        let im_takt = gezeigt + FEIN_JE_S as f64 / f64::from(bilder);
        let bis = if (fertig - RUECKSTAND_MAX as f64..=fertig).contains(&im_takt) {
            im_takt
        } else {
            fertig
        };
        let von = gezeigt
            .max(bis - HUELLE_MAX as f64)
            .max(self.anfang as f64)
            .min(bis);
        let dauer = bis - von;
        let aelteste = fertig - FEINE as f64;
        let grenze =
            |j: usize| (von + dauer * j as f64 / SCHEIBEN as f64 - aelteste).round() as usize;
        for j in 0..SCHEIBEN {
            let a = grenze(j).min(FEINE - 1);
            let b = grenze(j + 1).clamp(a + 1, FEINE);
            let leer = if dauer > 0.0 {
                self.scheiben[a]
            } else {
                [0.0; 2]
            };
            let strecke = if dauer > 0.0 { a..b } else { 0..0 };
            let paar = self.scheiben[strecke]
                .iter()
                .fold(leer, |[tal, spitze], [t, s]| [tal.min(*t), spitze.max(*s)]);
            bild[AB_HUELLE + 2 * j..][..2].copy_from_slice(&paar.map(|x| wert_byte(f64::from(x))));
            for (k, x) in paar.into_iter().enumerate() {
                bild[AB_WELLE + 8 * j + 4 * k..][..4].copy_from_slice(&x.to_le_bytes());
            }
        }
        let rueckstand = (self.ende - bis) / FEIN_JE_S as f64;
        let mut zeit = Bildzeit {
            geraet_s: self.wann.geraet_s - rueckstand,
            dauer_s: dauer / FEIN_JE_S as f64,
            ..Bildzeit::UNBEKANNT
        };
        if let Some(plan) = self.wann.plan {
            zeit.tick = plan.tick - rueckstand * plan.ticks_je_s;
            zeit.bpm = plan.ticks_je_s * 60.0 / f64::from(PPQ);
            // Was das Gerät rechnet, gilt am Ende seines Blocks: dort, wo auch der jüngste Frame steht.
            zeit.innen_tick = plan.tick;
        }
        zeit.schreibe(bild);
        bis
    }
}

/// Die Zeiten eines Bildes. NaN: unbekannt.
struct Bildzeit {
    /// Das Ende der Hülle auf der Uhr des Geräts und auf dem Plan, dazu Tempo und Länge.
    geraet_s: f64,
    tick: f64,
    bpm: f64,
    dauer_s: f64,
    /// Der Tick, zu dem die Innenwerte gelten.
    innen_tick: f64,
}

impl Bildzeit {
    const UNBEKANNT: Self = Self {
        geraet_s: f64::NAN,
        tick: f64::NAN,
        bpm: f64::NAN,
        dauer_s: 0.0,
        innen_tick: f64::NAN,
    };

    fn schreibe(&self, bild: &mut Bytefolge) {
        bild[AB_GERAET..AB_EIGEN].copy_from_slice(&self.geraet_s.to_le_bytes());
        bild[AB_ZEIT..][..8].copy_from_slice(&self.tick.to_le_bytes());
        bild[AB_ZEIT + 8..][..4].copy_from_slice(&(self.bpm as f32).to_le_bytes());
        bild[AB_ZEIT + 12..][..4].copy_from_slice(&(self.dauer_s as f32).to_le_bytes());
        bild[AB_INNENTICK..].copy_from_slice(&self.innen_tick.to_le_bytes());
    }
}

/// Was je Quelle von Bild zu Bild bleibt, damit die Schwingung steht: ihre Fensterlänge und ihre letzte Gestalt. Dazu das
/// Spektrum, das nicht in jedem Bild neu gerechnet wird.
#[derive(Debug)]
pub struct Nachlauf {
    /// Platz in [`FENSTER_MS`].
    stufe: usize,
    /// Seit welchem Stand des Verlaufs ein kürzeres Fenster genügt.
    kuerzer_seit: Option<u64>,
    gestalt: Option<[f64; GROB]>,
    /// Der Stand des Verlaufs beim letzten Spektrum.
    spektrum_bei: Option<u64>,
    spektrum: [u8; BAENDER],
    /// Der tiefste starke Ton darin, in Hz.
    ton: f64,
}

impl Default for Nachlauf {
    fn default() -> Self {
        Self {
            stufe: 0,
            kuerzer_seit: None,
            gestalt: None,
            spektrum_bei: None,
            spektrum: [0; BAENDER],
            ton: 1.0 / PERIODE_MAX_S,
        }
    }
}

impl Nachlauf {
    /// Nimmt die Fensterstufe `noetig`: eine längere sofort, eine kürzere erst nach `halten` Frames am Stück.
    fn waehle_fenster(&mut self, noetig: usize, stand: u64, halten: u64) {
        if noetig == self.stufe {
            self.kuerzer_seit = None;
            return;
        }
        if noetig < self.stufe {
            let seit = *self.kuerzer_seit.get_or_insert(stand);
            if stand.saturating_sub(seit) < halten {
                return;
            }
        }
        self.stufe = noetig;
        self.kuerzer_seit = None;
        self.gestalt = None;
    }
}

/// Ein Band des Spektrums, in Zeilen der Transformation.
#[derive(Debug, Clone, Copy)]
struct Band {
    /// Die erste Zeile im Band und die erste dahinter.
    zeilen: (usize, usize),
    /// Die (geometrische) Mitte.
    mitte: f64,
}

/// Rechnet Bilder. Alle Felder sind einmal angelegt; je Bild wird nichts alloziert.
#[derive(Debug)]
pub struct Rechner {
    rate: f64,
    fenster: Vec<f64>,
    /// Macht aus der Leistung zweier Spiegelzeilen das Quadrat der Amplitude, gemittelt über beide Seiten.
    norm: f64,
    re: Vec<f64>,
    im: Vec<f64>,
    /// Je Zeile das Amplitudenquadrat: 1,0 ist ein Sinus mit 0 dBFS.
    leistung: Vec<f64>,
    baender: Vec<Band>,
    /// Die Frames dieses Bildes.
    frames: Vec<[f32; 2]>,
    /// Laufende Summe der Mitte über `frames`, eine Stelle länger: Ein Mittel über eine Strecke ist eine Differenz.
    summen: Vec<f64>,
    bedarf: usize,
}

impl Rechner {
    pub fn neu(rate: u32) -> Self {
        let rate = f64::from(rate.max(1));
        let fenster = hann(FENSTER);
        let summe: f64 = fenster.iter().sum();
        let zeile_hz = rate / FFT_LAENGE as f64;
        let kante = |i: usize| {
            TIEFSTE_HZ * (HOECHSTE_HZ / TIEFSTE_HZ).powf(i as f64 / BAENDER as f64) / zeile_hz
        };
        let baender = (0..BAENDER)
            .map(|i| {
                let (unten, oben) = (kante(i), kante(i + 1));
                Band {
                    zeilen: (unten.ceil() as usize, oben.ceil() as usize),
                    mitte: (unten * oben).sqrt(),
                }
            })
            .collect();
        let laengste = FENSTER_MS[FENSTER_MS.len() - 1] / 1000.0;
        let schwingung = ((laengste + SUCHWEITE * PERIODE_MAX_S) * rate).ceil() as usize + 4;
        let bedarf = FENSTER
            .max(schwingung)
            .max((PEGEL_S * rate).ceil() as usize)
            .max(((FEINE + 1) as f64 / FEIN_JE_S as f64 * rate).ceil() as usize)
            .min(VERLAUF_FRAMES);
        Self {
            rate,
            fenster,
            // Ein Sinus der Amplitude A steht nach dem Fenster mit |X| = A · Σw / 2 in seiner Zeile.
            norm: (2.0 / summe).powi(2) / 4.0,
            re: vec![0.0; FFT_LAENGE],
            im: vec![0.0; FFT_LAENGE],
            leistung: vec![0.0; FFT_LAENGE / 2 + 1],
            baender,
            frames: Vec::with_capacity(bedarf),
            summen: Vec::with_capacity(bedarf + 1),
            bedarf,
        }
    }

    /// Holt die jüngsten Frames. Getrennt vom Rechnen, damit das Schloss um einen Verlauf nur eine Kopie lang zu ist.
    pub fn lade(&mut self, verlauf: &Verlauf) {
        verlauf.letzte(self.bedarf, &mut self.frames);
    }

    /// Das Bild der geladenen Frames.
    pub fn bild(&mut self, nachlauf: &mut Nachlauf, stand: u64) -> Bytefolge {
        let pegel_frames = ((PEGEL_S * self.rate).ceil() as usize).min(self.frames.len());
        let mut spitze = [0.0f32; 2];
        let mut quadrat = [0.0f64; 2];
        for frame in &self.frames[self.frames.len() - pegel_frames..] {
            for ((s, q), x) in spitze.iter_mut().zip(&mut quadrat).zip(frame) {
                *s = s.max(x.abs());
                *q += f64::from(*x) * f64::from(*x);
            }
        }
        if spitze[0].max(spitze[1]) < SIGNAL_AB {
            return stilles_bild(MERKER_GEWUENSCHT, 0);
        }
        let effektiv = quadrat.map(|q| (q / pegel_frames as f64).sqrt() as f32);

        let mut bild = [0u8; BILD_BYTES];
        kopf(
            &mut bild,
            MERKER_SIGNAL | MERKER_GEWUENSCHT,
            [spitze[0], spitze[1], effektiv[0], effektiv[1]].map(pegel_db),
        );
        let alt = |bei: u64| stand.saturating_sub(bei) as f64 >= self.rate / SPEKTREN_JE_S;
        if nachlauf.spektrum_bei.is_none_or(alt) {
            nachlauf.spektrum_bei = Some(stand);
            self.spektrum(&mut nachlauf.spektrum);
            nachlauf.ton = self
                .tiefster_starker_ton()
                .unwrap_or(0.0)
                .max(1.0 / PERIODE_MAX_S);
        }
        bild[AB_SPEKTRUM..AB_SCHWINGUNG].copy_from_slice(&nachlauf.spektrum);
        let mut welle = [0.0; PUNKTE];
        self.schwingung(nachlauf, stand, &mut welle);
        let mut paare = [0.0; 2 * PAARE];
        let ab = self.frames.len().saturating_sub(PAARE * PAAR_ABSTAND);
        for (paar, frame) in paare
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .zip(self.frames[ab..].iter().step_by(PAAR_ABSTAND))
        {
            *paar = frame.map(f64::from);
        }
        let betraege = [
            fuelle(&welle, &mut bild[AB_SCHWINGUNG..AB_PAARE]),
            // Ein Teiler für beide Seiten, sonst ginge die Balance verloren.
            fuelle(&paare, &mut bild[AB_PAARE..AB_HUELLE]),
        ];
        for (platz, betrag) in bild[AB_BETRAEGE..AB_ZEIT]
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(betraege)
        {
            *platz = betrag.to_le_bytes();
        }
        bild
    }

    /// Das Spektrum der geladenen Frames, wie das Bild es trägt; sein Fenster endet am jüngsten.
    pub fn spektrum(&mut self, ziel: &mut [u8; BAENDER]) {
        self.transformiere();
        for (byte, band) in ziel.iter_mut().zip(&self.baender) {
            *byte = band_byte(self.band_db(*band));
        }
    }

    /// Die Spitze beider Seiten über dieselbe Zeit wie im Bild, auf der Skala der Bänder.
    pub fn spitze(&self) -> u8 {
        let ab = (PEGEL_S * self.rate).ceil() as usize;
        let spitze = self.frames[self.frames.len().saturating_sub(ab)..]
            .iter()
            .flatten()
            .fold(0.0f32, |a, x| a.max(x.abs()));
        band_byte(f64::from(pegel_db(spitze)))
    }

    /// Die feinen Scheiben der geladenen Frames, `stand` wie bei [`Rechner::bild`]. Gezählt wird vom ersten Frame des
    /// Verlaufs an: Dieselbe Scheibe hat in jedem Bild dieselbe Nummer und denselben Inhalt. `anfang` ist
    /// [`Verlauf::anfang`], `wann` gilt für den jüngsten Frame.
    pub fn feinspur(&self, stand: u64, anfang: u64, wann: Augenblick) -> Feinspur {
        let rate = self.rate as u64;
        let fertig = stand * FEIN_JE_S / rate;
        let platz = |frame: u64| (frame + self.frames.len() as u64).saturating_sub(stand) as usize;
        let scheibe = |i: usize| {
            let k = (fertig + i as u64).checked_sub(FEINE as u64)?;
            let [a, b] = [k, k + 1].map(|k| platz((k * rate).div_ceil(FEIN_JE_S)));
            let mut mitten = self
                .frames
                .get(a..b)?
                .iter()
                .map(|f| 0.5 * (f64::from(f[0]) + f64::from(f[1])));
            let erste = mitten.next()?;
            let (tal, spitze) = mitten.fold((erste, erste), |(t, s), x| (t.min(x), s.max(x)));
            Some([tal, spitze].map(|x| x as f32))
        };
        Feinspur {
            fertig,
            anfang: (anfang * FEIN_JE_S).div_ceil(rate),
            ende: stand as f64 * FEIN_JE_S as f64 / self.rate,
            wann,
            scheiben: std::array::from_fn(|i| scheibe(i).unwrap_or_default()),
        }
    }

    /// Fenster, Transformation und das Amplitudenquadrat je Zeile.
    ///
    /// Links und rechts gehen als Real- und Imaginärteil durch eine Transformation. Für zwei reelle Signale gilt
    /// `(|L|² + |R|²) / 2 = (|Z[k]|² + |Z[N−k]|²) / 4`; gemittelt wird also die Leistung beider Seiten, nicht das
    /// Signal: Ein gegenphasiger Klang löscht sich in der Mitte aus, im Spektrum steht er.
    fn transformiere(&mut self) {
        self.re.fill(0.0);
        self.im.fill(0.0);
        let ab = self.frames.len().saturating_sub(FENSTER);
        for ((re, im), (frame, w)) in self
            .re
            .iter_mut()
            .zip(&mut self.im)
            .zip(self.frames[ab..].iter().zip(&self.fenster))
        {
            *re = f64::from(frame[0]) * w;
            *im = f64::from(frame[1]) * w;
        }
        fft(&mut self.re, &mut self.im);
        let quadrat = |k: usize| self.re[k] * self.re[k] + self.im[k] * self.im[k];
        for (k, ziel) in self.leistung.iter_mut().enumerate() {
            *ziel = self.norm * (quadrat(k) + quadrat((FFT_LAENGE - k) % FFT_LAENGE));
        }
    }

    /// Eine Zeile in dBFS, nie unter dem Boden. Negative Zeilen sind gespiegelt, wie bei jedem reellen Signal.
    fn zeile_db(&self, k: isize) -> f64 {
        self.leistung
            .get(k.unsigned_abs())
            .map_or(f64::from(STILL_DB), |p| leistung_db(*p))
    }

    /// Die stärkste Zeile im Band; wo weniger als zwei liegen, auch der Wert zwischen ihnen.
    fn band_db(&self, band: Band) -> f64 {
        let (erste, dahinter) = band.zeilen;
        let staerkste = self
            .leistung
            .get(erste..dahinter)
            .unwrap_or(&[])
            .iter()
            .fold(0.0f64, |a, b| a.max(*b));
        let db = leistung_db(staerkste);
        if dahinter - erste >= 2 {
            return db;
        }
        let k = band.mitte.floor();
        let z = k as isize;
        db.max(kubisch(
            [z - 1, z, z + 1, z + 2].map(|k| self.zeile_db(k)),
            band.mitte - k,
        ))
    }

    /// Die Frequenz des tiefsten Tons, der höchstens [`STARK_DB`] unter dem stärksten liegt.
    fn tiefster_starker_ton(&self) -> Option<f64> {
        let zeile_hz = self.rate / FFT_LAENGE as f64;
        let ab = ((TIEFSTE_HZ / zeile_hz).ceil() as usize).max(1);
        let bis = ((TON_BIS_HZ / zeile_hz) as usize).min(self.leistung.len() - 1);
        let staerkster = (ab..bis).fold(0.0f64, |a, k| a.max(self.leistung[k]));
        let schwelle = staerkster * 10f64.powf(-STARK_DB / 10.0);
        let k = (ab..bis).find(|&k| {
            let p = self.leistung[k];
            p > 0.0 && p >= schwelle && p >= self.leistung[k - 1] && p > self.leistung[k + 1]
        })?;
        // Der Scheitel der Parabel durch die drei Zeilen.
        let [a, b, c] = [k - 1, k, k + 1].map(|k| leistung_db(self.leistung[k]));
        let biegung = a - 2.0 * b + c;
        let versatz = if biegung < 0.0 {
            (0.5 * (a - c) / biegung).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        Some((k as f64 + versatz) * zeile_hz)
    }

    fn mitte(&self, k: isize) -> f64 {
        usize::try_from(k)
            .ok()
            .and_then(|k| self.frames.get(k))
            .map_or(0.0, |f| 0.5 * (f64::from(f[0]) + f64::from(f[1])))
    }

    /// Die grobe Gestalt einer Schwingung ab `beginn`: Mittel über [`GROB`] gleich lange Strecken, auf Energie 1 gebracht.
    fn gestalt(&self, beginn: f64, laenge: f64) -> [f64; GROB] {
        let grenze = |j: usize| (beginn + j as f64 * laenge / GROB as f64).round() as usize;
        let mut werte: [f64; GROB] = std::array::from_fn(|j| {
            let a = grenze(j);
            let b = grenze(j + 1).max(a + 1);
            match (self.summen.get(a), self.summen.get(b)) {
                (Some(von), Some(bis)) => (bis - von) / (b - a) as f64,
                _ => 0.0,
            }
        });
        let energie: f64 = werte.iter().map(|w| w * w).sum();
        if energie > 0.0 {
            let faktor = energie.sqrt().recip();
            werte.iter_mut().for_each(|w| *w *= faktor);
        }
        werte
    }

    /// Schreibt die Schwingung der Mitte: ab einem steigenden Nulldurchgang, zwei bis vier Perioden des tiefsten starken
    /// Tons, höchstens 40 ms, ungeregelt.
    ///
    /// Ein Nulldurchgang allein hält das Bild nicht an: Ein Klang mit Obertönen hat mehrere je Periode, und das Bild
    /// spränge zwischen ihnen. Genommen wird der, hinter dem die Schwingung dem letzten Bild am ähnlichsten sieht; beim
    /// ersten Bild ist das Vorbild ein Sinus des gefundenen Tons.
    fn schwingung(&mut self, nachlauf: &mut Nachlauf, stand: u64, ziel: &mut [f64]) {
        let ton = nachlauf.ton;
        let noetig = FENSTER_MS
            .iter()
            .position(|ms| ms / 1000.0 * ton >= 2.0)
            .unwrap_or(FENSTER_MS.len() - 1);
        nachlauf.waehle_fenster(noetig, stand, (KUERZEN_NACH_S * self.rate) as u64);
        let laenge = FENSTER_MS[nachlauf.stufe] / 1000.0 * self.rate;

        let mut summe = 0.0;
        self.summen.clear();
        self.summen.push(0.0);
        for f in &self.frames {
            summe += 0.5 * (f64::from(f[0]) + f64::from(f[1]));
            self.summen.push(summe);
        }

        let spaetester = (self.frames.len() as f64 - 3.0 - laenge).max(1.0);
        let fruehester = (spaetester - SUCHWEITE / ton * self.rate).max(1.0);
        let vorbild = nachlauf.gestalt.unwrap_or_else(|| {
            let schritt = TAU * ton * laenge / self.rate / GROB as f64;
            std::array::from_fn(|j| ((j as f64 + 0.5) * schritt).sin())
        });
        let mut beginn = spaetester;
        let mut beste: Option<(f64, [f64; GROB])> = None;
        // Zwei Durchgänge näher als zwei Punkte des Bildes sind für das Auge derselbe.
        let abstand = 2.0 * laenge / PUNKTE as f64;
        let mut zuletzt = f64::INFINITY;
        for k in (fruehester as isize..=spaetester as isize).rev() {
            let (vorher, nachher) = (self.mitte(k - 1), self.mitte(k));
            if vorher >= 0.0 || nachher < 0.0 {
                continue;
            }
            let stelle = (k - 1) as f64 + vorher / (vorher - nachher);
            if zuletzt - stelle < abstand {
                continue;
            }
            zuletzt = stelle;
            let gestalt = self.gestalt(stelle, laenge);
            let gleich: f64 = gestalt.iter().zip(&vorbild).map(|(a, b)| a * b).sum();
            if beste.is_none_or(|(bisher, _)| gleich > bisher + VORSPRUNG) {
                beste = Some((gleich, gestalt));
                beginn = stelle;
            }
        }
        if let Some((_, gestalt)) = beste {
            nachlauf.gestalt = Some(gestalt);
        }
        self.zeichne(beginn, laenge / PUNKTE as f64, ziel);
    }

    /// Legt die Mitte ab `beginn` auf die Punkte, `schritt` Samples je Punkt.
    fn zeichne(&self, beginn: f64, schritt: f64, ziel: &mut [f64]) {
        if schritt <= 1.0 {
            for (j, wert) in ziel.iter_mut().enumerate() {
                let stelle = beginn + j as f64 * schritt;
                let k = stelle.floor();
                let z = k as isize;
                *wert = kubisch([z - 1, z, z + 1, z + 2].map(|k| self.mitte(k)), stelle - k);
            }
            return;
        }
        // Mehr Samples als Punkte: Je zwei Punkte zeigen Tal und Spitze ihrer Strecke, in ihrer Reihenfolge.
        let grenze = |j: usize| (beginn + j as f64 * schritt).ceil() as isize;
        let (paare, _) = ziel.as_chunks_mut::<2>();
        for (j, paar) in paare.iter_mut().enumerate() {
            let a = grenze(2 * j);
            let b = grenze(2 * j + 2).max(a + 1);
            let erster = self.mitte(a);
            let (mut tal, mut spitze) = ((a, erster), (a, erster));
            for k in a + 1..b {
                let x = self.mitte(k);
                if x < tal.1 {
                    tal = (k, x);
                }
                if x > spitze.1 {
                    spitze = (k, x);
                }
            }
            *paar = if tal.0 <= spitze.0 {
                [tal.1, spitze.1]
            } else {
                [spitze.1, tal.1]
            };
        }
    }
}

/// Ein Bild ohne Inhalt: Stille, oder (ohne [`MERKER_GEWUENSCHT`]) eine Quelle, die gerade nicht gemessen wird.
pub fn stilles_bild(merker: u8, quelle: u32) -> Bytefolge {
    let mut bild = [0u8; BILD_BYTES];
    kopf(&mut bild, merker, [STILL_DB; 4]);
    trage_ein(&mut bild, quelle, None);
    bild
}

/// Trägt ein, woher das Bild stammt und was Gerät und Effektkette der Spur rechnen. Ein stilles Bild bekommt es auch: Eine
/// Stimme mit geschlossenem Filter ist nicht zu hören, und doch läuft ihre Hülle.
pub fn trage_ein(bild: &mut Bytefolge, quelle: u32, werte: Option<&Rechenwerte>) {
    bild[3] &= !MERKER_INNEN;
    if werte.is_some() {
        bild[3] |= MERKER_INNEN;
    }
    let Rechenwerte { innen, kette } = werte.copied().unwrap_or(Rechenwerte::NICHTS);
    let werte = [
        innen.filter_hz.to_le_bytes(),
        innen.huelle.to_le_bytes(),
        innen.filterhuelle.to_le_bytes(),
        innen.lfo.to_le_bytes(),
        innen.ton_hz.to_le_bytes(),
        innen.anschlaege.to_le_bytes(),
        innen.seit_s.to_le_bytes(),
        quelle.to_le_bytes(),
    ];
    for (platz, wert) in bild[AB_INNEN..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(werte)
    {
        *platz = wert;
    }
    for (platz, wert) in bild[AB_EIGEN..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(innen.eigen)
    {
        *platz = wert.to_le_bytes();
    }
    let plaetze = kette.plaetze.iter().flat_map(|p: &Kettenplatz| {
        [
            p.kurz.to_le_bytes(),
            p.pegel.to_le_bytes(),
            p.jetzt.to_le_bytes(),
        ]
    });
    for (platz, wort) in bild[AB_KETTE..]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(std::iter::once(kette.ein.to_le_bytes()).chain(plaetze))
    {
        *platz = wort;
    }
}

/// Setzt die laufende Nummer. Jede Verbindung zählt die Bilder, die sie wirklich bekommt.
pub fn nummeriere(bild: &mut Bytefolge, nummer: u32) {
    bild[12..16].copy_from_slice(&nummer.to_le_bytes());
}

fn kopf(bild: &mut Bytefolge, merker: u8, pegel: [f32; 4]) {
    bild[..4].copy_from_slice(&[b'H', b'A', FASSUNG, merker]);
    let zahlen = [BAENDER, PUNKTE, PAARE, SCHEIBEN].map(|n| n as u16);
    for (platz, zahl) in bild[4..12].as_chunks_mut::<2>().0.iter_mut().zip(zahlen) {
        *platz = zahl.to_le_bytes();
    }
    for (platz, wert) in bild[AB_PEGEL..AB_SPEKTRUM]
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .zip(pegel)
    {
        *platz = wert.to_le_bytes();
    }
    // Die Zeit trägt die Hülle ein; ohne sie gibt es keine.
    Bildzeit::UNBEKANNT.schreibe(bild);
}

fn pegel_db(x: f32) -> f32 {
    if x > 0.0 {
        (20.0 * x.log10()).max(STILL_DB)
    } else {
        STILL_DB
    }
}

fn leistung_db(p: f64) -> f64 {
    10.0 * p.max(1e-12).log10()
}

fn band_byte(db: f64) -> u8 {
    // Die Umwandlung sättigt: unter null wird 0, über 255 wird 255.
    ((db - BAND_NULL_DB) * 255.0 / -BAND_NULL_DB).round() as u8
}

fn wert_byte(x: f64) -> u8 {
    ((x * 127.0).round().clamp(-127.0, 127.0) as i8).cast_unsigned()
}

/// Legt die Werte so auf Bytes, dass ihr größter Betrag ±127 wird, und gibt ihn zurück. Unter [`SIGNAL_AB`] bleibt das
/// Feld null: Die Mitte eines gegenphasigen Klangs ist leer, kein Rauschen in voller Höhe.
fn fuelle(werte: &[f64], ziel: &mut [u8]) -> f32 {
    let betrag = werte.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    if betrag < f64::from(SIGNAL_AB) {
        return 0.0;
    }
    for (byte, x) in ziel.iter_mut().zip(werte) {
        *byte = wert_byte(x / betrag);
    }
    betrag as f32
}

/// Zwischen `p[1]` und `p[2]`, `t` von 0 bis 1: Catmull-Rom, glatt durch alle vier Werte.
fn kubisch(p: [f64; 4], t: f64) -> f64 {
    p[1] + 0.5
        * t
        * (p[2] - p[0]
            + t * (2.0 * p[0] - 5.0 * p[1] + 4.0 * p[2] - p[3]
                + t * (3.0 * (p[1] - p[2]) + p[3] - p[0])))
}

#[cfg(test)]
mod tests {
    use super::super::super::sequenzer::Innen;
    use super::*;

    fn verlauf(rate: u32, frames: usize, ton: impl Fn(f64) -> [f64; 2]) -> Verlauf {
        let mut v = Verlauf::neu();
        for n in 0..frames {
            let [l, r] = ton(n as f64 / f64::from(rate));
            v.nimm(&[l as f32, r as f32]);
        }
        v
    }

    fn bild_von(rate: u32, v: &Verlauf) -> Bytefolge {
        let mut rechner = Rechner::neu(rate);
        rechner.lade(v);
        rechner.bild(&mut Nachlauf::default(), v.gesamt())
    }

    fn sinus(hz: f64, t: f64) -> f64 {
        (TAU * hz * t).sin()
    }

    fn spektrum(b: &Bytefolge) -> &[u8] {
        &b[AB_SPEKTRUM..AB_SCHWINGUNG]
    }

    fn welle(b: &Bytefolge) -> Vec<i32> {
        b[AB_SCHWINGUNG..AB_PAARE]
            .iter()
            .map(|x| i32::from(x.cast_signed()))
            .collect()
    }

    fn zu_zweit(bytes: &[u8]) -> Vec<[i32; 2]> {
        let (paare, _) = bytes.as_chunks::<2>();
        paare
            .iter()
            .map(|paar| paar.map(|x| i32::from(x.cast_signed())))
            .collect()
    }

    fn paare(b: &Bytefolge) -> Vec<[i32; 2]> {
        zu_zweit(&b[AB_PAARE..AB_HUELLE])
    }

    fn huelle(b: &Bytefolge) -> Vec<[i32; 2]> {
        zu_zweit(&b[AB_HUELLE..AB_BETRAEGE])
    }

    fn f32_bei(b: &Bytefolge, ab: usize) -> f32 {
        f32::from_le_bytes(std::array::from_fn(|j| b[ab + j]))
    }

    /// Der größte Betrag der Schwingung und der Paare.
    fn betraege(b: &Bytefolge) -> [f32; 2] {
        std::array::from_fn(|i| f32_bei(b, AB_BETRAEGE + 4 * i))
    }

    /// Tick am Ende der Hülle, Tempo und Dauer.
    fn zeit(b: &Bytefolge) -> (f64, f32, f32) {
        let tick = f64::from_le_bytes(std::array::from_fn(|j| b[1288 + j]));
        (tick, f32_bei(b, 1296), f32_bei(b, 1300))
    }

    /// Das Ende der Hülle auf der Uhr des Geräts.
    fn geraet_s(b: &Bytefolge) -> f64 {
        f64::from_le_bytes(std::array::from_fn(|j| b[1592 + j]))
    }

    /// Der Tick der Innenwerte.
    fn innen_tick(b: &Bytefolge) -> f64 {
        f64::from_le_bytes(std::array::from_fn(|j| b[1712 + j]))
    }

    /// Die Hülle in voller Auflösung.
    fn feine(b: &Bytefolge) -> [[f32; 2]; SCHEIBEN] {
        std::array::from_fn(|j| [0, 4].map(|k| f32_bei(b, 1304 + 8 * j + k)))
    }

    /// Die Schwingung in Stufen von 0 dBFS (127), wie die Oberfläche sie zeichnet.
    fn wahre_welle(b: &Bytefolge) -> Vec<f64> {
        let betrag = f64::from(betraege(b)[0]);
        welle(b).iter().map(|w| f64::from(*w) * betrag).collect()
    }

    fn pegel(b: &Bytefolge) -> [f32; 4] {
        std::array::from_fn(|i| {
            f32::from_le_bytes(std::array::from_fn(|j| b[AB_PEGEL + 4 * i + j]))
        })
    }

    /// Das Band, in dem eine Frequenz liegt.
    fn band(hz: f64) -> usize {
        (BAENDER as f64 * (hz / TIEFSTE_HZ).ln() / (HOECHSTE_HZ / TIEFSTE_HZ).ln()) as usize
    }

    /// Ein Sinus mit 0 dBFS steht in seinem Band auf 255. Auch bei 1 kHz, das bei 48 kHz neben jeder Zeile liegt, und
    /// bei 50 Hz, wo die Zeilen breiter sind als die Bänder. Kontrolle: Zwölf Bänder daneben (0,75 Oktaven) liegt alles
    /// unter −79 dBFS, auch bei 96 kHz, wo das Fenster nur halb so lang ist.
    #[test]
    fn ein_sinus_mit_vollaussteuerung_steht_in_seinem_band_auf_255() {
        assert_eq!(band(1000.0), 90);
        for rate in [44_100, 48_000, 96_000] {
            for hz in [50.0, 1000.0, 9000.0] {
                let b = bild_von(
                    rate,
                    &verlauf(rate, 12_000, |t| [sinus(hz, t), sinus(hz, t)]),
                );
                let s = spektrum(&b);
                let i = band(hz);
                assert!(s[i] >= 253, "{rate} Hz, Ton {hz}: Band {i} = {}", s[i]);
                if hz > 500.0 {
                    let fern = s[..i - 12].iter().chain(&s[i + 13..]).max().unwrap();
                    assert!(*fern <= 45, "{rate} Hz, Ton {hz}: daneben {fern}");
                }
                let [sl, sr, el, er] = pegel(&b);
                assert!(sl.abs() < 0.1 && sr.abs() < 0.1, "Spitze {sl} {sr}");
                // Der Effektivwert geht über 66,7 ms, bei 50 Hz also über dreieindrittel Perioden.
                assert!(
                    (el + 3.01).abs() < 0.2 && (er + 3.01).abs() < 0.2,
                    "Effektivwert {el} {er}"
                );
                assert_eq!(b[3], MERKER_SIGNAL | MERKER_GEWUENSCHT);
            }
        }
    }

    /// Gemittelt wird die Leistung: Nur links heißt 3 dB tiefer (8 Stufen), und Gegenphase löscht nichts aus.
    #[test]
    fn eine_seite_und_gegenphase_stehen_im_spektrum() {
        let links = bild_von(48_000, &verlauf(48_000, 8_192, |t| [sinus(1000.0, t), 0.0]));
        assert!(
            (245..=248).contains(&spektrum(&links)[90]),
            "nur links: {}",
            spektrum(&links)[90]
        );
        let gegen = bild_von(
            48_000,
            &verlauf(48_000, 8_192, |t| [sinus(1000.0, t), -sinus(1000.0, t)]),
        );
        assert!(spektrum(&gegen)[90] >= 253);
        assert!(welle(&gegen).iter().all(|w| *w == 0), "die Mitte ist leer");
        assert_eq!(betraege(&gegen)[0], 0.0);
        assert!(paare(&gegen).iter().any(|[l, r]| *l == 127 && *r == -127));
    }

    /// Auch leise nutzt die Kurve alle Stufen. Ein Sinus mit −60 dBFS links und halb so laut rechts: Auf ±127 = 0 dBFS
    /// bliebe davon überall null. Die Balance der Paare bleibt, und mit dem Betrag kommt die wahre Höhe zurück.
    #[test]
    fn ein_leiser_sinus_nutzt_alle_stufen() {
        let leise = |t: f64| [0.001 * sinus(440.0, t), 0.0005 * sinus(440.0, t)];
        let b = bild_von(48_000, &verlauf(48_000, 9_000, leise));
        let mut stufen = welle(&b);
        stufen.sort_unstable();
        stufen.dedup();
        assert!(stufen.len() >= 100, "nur {} Stufen", stufen.len());
        assert_eq!((stufen.first(), stufen.last()), (Some(&-127), Some(&127)));
        let [mitte, seiten] = betraege(&b);
        assert!((mitte / 0.000_75 - 1.0).abs() < 0.01, "Mitte {mitte}");
        assert!((seiten / 0.001 - 1.0).abs() < 0.01, "Seiten {seiten}");
        let paare = paare(&b);
        assert_eq!(paare.iter().map(|[l, _]| l.abs()).max(), Some(127));
        assert!(paare.iter().all(|[l, r]| (l - 2 * r).abs() <= 2));
    }

    /// Ein Ausklang steht so tief, wie er ist. 60 ms nach dem Anschlag zeigt die Spitze des Pegels noch den Anschlag,
    /// das Fenster der Schwingung liegt schon im leisen Rest.
    #[test]
    fn ein_ausklang_traegt_seine_eigene_hoehe() {
        let b = bild_von(
            48_000,
            &verlauf(48_000, 9_600 + 2_880, |t| {
                let nach = t - 0.2;
                let laut = if nach < 0.0 {
                    0.0
                } else {
                    (-nach / 0.03).exp()
                };
                [0.5 * laut * sinus(1000.0, nach); 2]
            }),
        );
        assert!(pegel(&b)[0] > -7.0, "Spitze {}", pegel(&b)[0]);
        // Das Fenster beginnt 2,6 bis 3,8 ms vor dem Ende: Die Hüllkurve steht dort bei 0,5 · e^(−1,9).
        let betrag = betraege(&b)[0];
        assert!((0.070..0.080).contains(&betrag), "Betrag {betrag}");
    }

    #[test]
    fn stille_ist_ueberall_null() {
        for v in [Verlauf::neu(), verlauf(48_000, 9_000, |_| [0.0, 0.0])] {
            let b = bild_von(48_000, &v);
            assert_eq!(
                b[3], MERKER_GEWUENSCHT,
                "kein Signal, aber die gewünschte Quelle"
            );
            assert_eq!(pegel(&b), [STILL_DB; 4]);
            assert!(b[AB_SPEKTRUM..AB_ZEIT].iter().all(|x| *x == 0));
            let (tick, bpm, dauer) = zeit(&b);
            assert!(tick.is_nan() && bpm.is_nan() && dauer == 0.0);
        }
    }

    /// Die Bytefolge, wie `ui/js/abgriff.js` sie liest.
    #[test]
    fn die_bytefolge_ist_die_vereinbarte() {
        let v = verlauf(48_000, 9_000, |_| [0.5, -0.25]);
        let mut rechner = Rechner::neu(48_000);
        rechner.lade(&v);
        let mut b = rechner.bild(&mut Nachlauf::default(), v.gesamt());
        assert_eq!(b[12..16], [0; 4]);
        nummeriere(&mut b, 0x0102_0304);
        assert_eq!(b.len(), 1720);
        assert_eq!(b[..4], [0x48, 0x41, 7, 3]);
        assert_eq!(b[4..12], [160, 0, 0, 2, 0, 1, 32, 0]);
        assert_eq!(b[12..16], [4, 3, 2, 1]);
        for (ist, soll) in pegel(&b).into_iter().zip([-6.02, -12.04, -6.02, -12.04]) {
            assert!((ist - soll).abs() < 0.01, "{ist} statt {soll}");
        }
        // Ohne Nulldurchgang beginnt die Schwingung am spätesten Platz: Gleichwert 0,125 der Mitte.
        assert!(welle(&b).iter().all(|w| *w == 127));
        assert!(paare(&b).iter().all(|paar| *paar == [127, -64]));
        assert_eq!(b[1280..1284], 0.125f32.to_le_bytes());
        assert_eq!(b[1284..1288], 0.5f32.to_le_bytes());
        assert_eq!(
            b[1216..1280],
            [0; 64],
            "die Hülle trägt erst die Verbindung ein"
        );
        let am_ende = Augenblick {
            geraet_s: 12.5,
            plan: Some(Zeit {
                tick: 7_200.0,
                ticks_je_s: 2_400.0,
            }),
        };
        rechner
            .feinspur(v.gesamt(), 0, am_ende)
            .huelle(&mut b, 0.0, 30);
        assert_eq!(b[1216..1280], [16; 64]);
        assert_eq!(b[1280..1284], 0.125f32.to_le_bytes(), "unberührt");
        assert_eq!(feine(&b), [[0.125; 2]; SCHEIBEN]);
        assert_eq!(zeit(&b), (7_200.0, 150.0, 1.0 / 15.0));
        assert_eq!(b[1592..1600], 12.5f64.to_le_bytes());
        assert_eq!(b[1712..1720], 7_200.0f64.to_le_bytes());

        let innen = Innen {
            filter_hz: 440.0,
            huelle: 0.5,
            filterhuelle: 0.25,
            lfo: -1.0,
            ton_hz: 55.0,
            anschlaege: 7,
            seit_s: 0.125,
            eigen: [0.75, 3.0, 1.0],
        };
        use crate::audio::effektfolge::Kette;
        let mut kette = Kette {
            ein: 0.5,
            ..Kette::KEINE
        };
        for (i, platz) in kette.plaetze.iter_mut().enumerate().take(2) {
            *platz = Kettenplatz {
                kurz: 0x0102_0304 + i as u32,
                pegel: 0.25,
                jetzt: 12.0,
            };
        }
        trage_ein(&mut b, 0x0001_FF1E, Some(&Rechenwerte { innen, kette }));
        assert_eq!(b[3], 7);
        assert_eq!(f32_bei(&b, 1612), 0.5);
        for (i, ab) in [1616, 1628].into_iter().enumerate() {
            assert_eq!(b[ab..ab + 4], [4 + i as u8, 3, 2, 1]);
            assert_eq!([4, 8].map(|n| f32_bei(&b, ab + n)), [0.25, 12.0]);
        }
        for ab in (1640..1712).step_by(12) {
            assert_eq!(b[ab..ab + 8], [0; 8], "ab Byte {ab} ist der Platz leer");
            assert!(f32_bei(&b, ab + 8).is_nan(), "und nennt nichts");
        }
        assert_eq!(innen_tick(&b), 7_200.0, "die Kette lässt ihn stehen");
        for (i, soll) in [440.0, 0.5, 0.25, -1.0, 55.0].into_iter().enumerate() {
            assert_eq!(f32_bei(&b, 1560 + 4 * i), soll);
        }
        assert_eq!(b[1580..1584], [7, 0, 0, 0]);
        assert_eq!(f32_bei(&b, 1584), 0.125);
        assert_eq!(b[1588..1592], [0x1E, 0xFF, 1, 0]);
        assert_eq!(
            [1600, 1604, 1608].map(|ab| f32_bei(&b, ab)),
            [0.75, 3.0, 1.0]
        );

        let leer = stilles_bild(0, 0x0002_0003);
        assert_eq!(leer[..4], [0x48, 0x41, 7, 0]);
        assert_eq!(leer[1588..1592], [3, 0, 2, 0]);
        assert!(geraet_s(&leer).is_nan() && innen_tick(&leer).is_nan());
        for ab in [
            1296, 1560, 1564, 1568, 1572, 1576, 1584, 1600, 1604, 1608, 1612, 1708,
        ] {
            assert!(f32_bei(&leer, ab).is_nan(), "Byte {ab}");
        }
    }

    /// Die Hülle endet auf ihrem Tick. Hängt sie dem jüngsten Frame nach, hängt auch der Tick nach, und zwar genau so
    /// weit: Zwei Bilder hintereinander schließen auch im Plan aneinander an.
    #[test]
    fn der_tick_steht_am_ende_der_huelle() {
        let v = verlauf(48_000, 9_600, |_| [0.5; 2]);
        let mut rechner = Rechner::neu(48_000);
        rechner.lade(&v);
        let am_ende = Augenblick {
            geraet_s: 2.0,
            plan: Some(Zeit {
                tick: 10_000.0,
                ticks_je_s: 2_400.0,
            }),
        };
        let fein = rechner.feinspur(v.gesamt(), 0, am_ende);
        let mut b = stilles_bild(0, 0);
        assert_eq!(fein.huelle(&mut b, 600.0, 30), 728.0);
        let (tick, bpm, dauer) = zeit(&b);
        assert!(
            (tick - 9_975.0).abs() < 1e-9,
            "vierzig Scheiben davor: {tick}"
        );
        assert_eq!((bpm, dauer), (150.0, 1.0 / 30.0));
        assert!((geraet_s(&b) - (2.0 - 40.0 / 3_840.0)).abs() < 1e-12);
        assert_eq!(innen_tick(&b), 10_000.0, "die Innenwerte hängen nicht nach");
    }

    /// Ein Live-Punkt steht unter dem Ton, der ihn macht. Ein Anschlag fällt bei 142 BPM auf einen bekannten Tick.
    #[test]
    fn die_innenwerte_stehen_auf_dem_tick_ihres_blocks() {
        const ANSCHLAG: (u64, f64) = (24_000, 3_840.0);
        let ticks_je_s = 142.0 / 60.0 * f64::from(PPQ);
        for block in [128u64, 441, 480, 512, 960] {
            for bilder in [15u32, 30, 60] {
                let mut v = Verlauf::neu();
                let mut rechner = Rechner::neu(48_000);
                let ton = vec![0.25; 2 * block as usize];
                let (mut gezeigt, mut gesendet, mut daneben) = (0.0, 0, 0.0f64);
                // Der Faden schaut sechzigmal je Sekunde nach, der Ton kommt in ganzen Blöcken.
                for runde in 1..=180u32 {
                    while v.gesamt() + block <= u64::from(runde) * 800 {
                        v.nimm(&ton);
                    }
                    if runde * bilder / 60 == gesendet {
                        continue;
                    }
                    gesendet = runde * bilder / 60;
                    rechner.lade(&v);
                    let geraet_s = v.gesamt() as f64 / 48_000.0;
                    let seit_s = geraet_s - ANSCHLAG.0 as f64 / 48_000.0;
                    let wann = Augenblick {
                        geraet_s,
                        plan: Some(Zeit {
                            tick: ANSCHLAG.1 + seit_s * ticks_je_s,
                            ticks_je_s,
                        }),
                    };
                    let mut b = stilles_bild(0, 0);
                    gezeigt = rechner
                        .feinspur(v.gesamt(), 0, wann)
                        .huelle(&mut b, gezeigt, bilder);
                    let anschlag = |tick: f64| tick - seit_s * ticks_je_s;
                    assert!(
                        (anschlag(innen_tick(&b)) - ANSCHLAG.1).abs() < 1e-6,
                        "{block} Frames, {bilder} Bilder: {}",
                        anschlag(innen_tick(&b))
                    );
                    daneben = daneben.max(ANSCHLAG.1 - anschlag(zeit(&b).0));
                }
                let halber = 0.5 * block as f64 / 48_000.0 * ticks_je_s;
                assert!(
                    block < 441 || daneben > halber,
                    "Kontrolle {block} Frames, {bilder} Bilder: nur {daneben} Ticks"
                );
            }
        }
    }

    /// Vor dem Anfang der Quelle steht nichts, auch keine Null: Die Hülle ist dann kürzer.
    #[test]
    fn vor_dem_anfang_der_quelle_gibt_es_keine_huelle() {
        let mut v = verlauf(48_000, 9_000, |_| [0.9; 2]);
        v.leere();
        v.nimm(&[0.25; 1_200]);
        let mut rechner = Rechner::neu(48_000);
        rechner.lade(&v);
        let mut b = stilles_bild(0, 0);
        rechner
            .feinspur(v.gesamt(), v.anfang(), Augenblick::UNBEKANNT)
            .huelle(&mut b, 0.0, 30);
        assert_eq!(zeit(&b).2, 0.0125, "600 Frames");
        assert_eq!(feine(&b), [[0.25; 2]; SCHEIBEN]);

        let nichts = rechner.feinspur(v.gesamt(), v.gesamt(), Augenblick::UNBEKANNT);
        assert_eq!(nichts.huelle(&mut b, 0.0, 30), 768.0);
        assert_eq!(zeit(&b).2, 0.0);
        assert_eq!(feine(&b), [[0.0; 2]; SCHEIBEN]);
    }

    /// Das Spektrum wird höchstens vierzigmal je Sekunde neu gerechnet; dazwischen steht das letzte, nie keines.
    #[test]
    fn das_spektrum_ruht_ein_bild_lang() {
        let mut v = verlauf(48_000, 9_000, |t| [sinus(1000.0, t); 2]);
        let mut rechner = Rechner::neu(48_000);
        let mut nachlauf = Nachlauf::default();
        let mut bild = |v: &Verlauf| {
            rechner.lade(v);
            rechner.bild(&mut nachlauf, v.gesamt())
        };
        let erstes = bild(&v);
        v.nimm(&[0.5; 2 * 800]);
        assert_eq!(spektrum(&bild(&v)), spektrum(&erstes), "nach 16,7 ms");
        v.nimm(&[0.5; 2 * 800]);
        assert_ne!(spektrum(&bild(&v)), spektrum(&erstes), "nach 33,3 ms");
    }

    /// Nichts fehlt, nichts kommt doppelt, und jede Scheibe ist gleich lang — bei jeder Rate, obwohl der Ton in
    /// Blöcken zu 480 Frames kommt und sechzigmal je Sekunde gerechnet wird. Alle 4801 Frames steht eine Spitze von
    /// einem Frame; gezählt wird, in wie vielen Scheiben eine zu sehen ist.
    #[test]
    fn die_huelle_schliesst_an_die_letzte_an() {
        for bilder in [15u32, 30, 45, 60] {
            let mut v = Verlauf::neu();
            let mut rechner = Rechner::neu(48_000);
            let (mut gezeigt, mut gesendet, mut spitzen) = (0.0, 0, 0);
            let mut laengen = Vec::new();
            for runde in 1..=240u32 {
                while v.gesamt() + 480 <= u64::from(runde) * 800 {
                    for _ in 0..480 {
                        let da = (v.gesamt() + 1).is_multiple_of(4_801);
                        v.nimm(&[if da { 0.9 } else { 0.0 }; 2]);
                    }
                }
                if runde * bilder / 60 == gesendet {
                    continue;
                }
                gesendet = runde * bilder / 60;
                rechner.lade(&v);
                let mut b = stilles_bild(0, 0);
                let bis = rechner
                    .feinspur(v.gesamt(), 0, Augenblick::UNBEKANNT)
                    .huelle(&mut b, gezeigt, bilder);
                laengen.push(bis - gezeigt);
                gezeigt = bis;
                spitzen += huelle(&b).iter().filter(|paar| paar[1] > 100).count();
            }
            assert_eq!(spitzen, 39, "{bilder} Bilder je Sekunde");
            let takt = 3_840.0 / f64::from(bilder);
            for (i, laenge) in laengen.iter().enumerate().skip(4) {
                assert!((laenge - takt).abs() < 1e-6, "{bilder}: Bild {i} {laenge}");
            }
        }
    }

    /// Nach einer Pause sind es die jüngsten 1/15 s, die älteste Scheibe zuerst, das Tal vor der Spitze. Eine Rampe von
    /// −1 nach 1 zeigt beides; ein Stand jenseits der Quelle gilt wie keiner.
    #[test]
    fn die_huelle_beginnt_mit_der_aeltesten_scheibe() {
        let v = verlauf(48_000, 9_600, |t| {
            [((t * 48_000.0 - 6_400.0) / 1_600.0 - 1.0).max(-1.0); 2]
        });
        let mut rechner = Rechner::neu(48_000);
        rechner.lade(&v);
        let fein = rechner.feinspur(v.gesamt(), 0, Augenblick::UNBEKANNT);
        for gezeigt in [0.0, 100.0, 5_000.0] {
            let mut b = stilles_bild(0, 0);
            assert_eq!(fein.huelle(&mut b, gezeigt, 30), 768.0);
            for (j, [tal, spitze]) in huelle(&b).into_iter().enumerate() {
                let soll = |frame: usize| (frame as f64 / 1_600.0 - 1.0) * 127.0;
                assert!((f64::from(tal) - soll(100 * j)).abs() <= 1.0);
                assert!((f64::from(spitze) - soll(100 * j + 99)).abs() <= 1.0);
            }
        }
    }

    /// Das Bild steht. Ein Klang mit starkem zweiten Oberton hat zwei steigende Nulldurchgänge je Periode; Bilder zu
    /// krummen Zeiten müssen trotzdem dieselbe Schwingung zeigen. Kontrolle: Derselbe Verlauf ohne Ausrichtung zeigt
    /// jedes Mal etwas anderes.
    #[test]
    fn die_schwingung_steht_ueber_viele_bilder() {
        let rate = 48_000;
        let klang = |t: f64| {
            let x = 0.35 * sinus(110.0, t) + 0.45 * sinus(220.0, t + 0.0007);
            [x, x]
        };
        let mut v = verlauf(rate, 9_000, klang);
        let mut rechner = Rechner::neu(rate);
        let mut nachlauf = Nachlauf::default();
        let mut erstes: Option<Vec<f64>> = None;
        let (mut groesste, mut roh_groesste) = (0.0f64, 0.0f64);
        let mut roh_erstes: Option<Vec<f64>> = None;
        let mut n = 9_000usize;
        for _ in 0..20 {
            for _ in 0..1_637 {
                let [l, r] = klang(n as f64 / f64::from(rate));
                v.nimm(&[l as f32, r as f32]);
                n += 1;
            }
            rechner.lade(&v);
            let w = wahre_welle(&rechner.bild(&mut nachlauf, v.gesamt()));
            let roh: Vec<f64> = rechner.frames[rechner.frames.len() - 960..]
                .iter()
                .map(|f| f64::from(f[0]) * 127.0)
                .collect();
            assert!((-0.5..4.5).contains(&w[0]), "Beginn bei {}", w[0]);
            let unterschied = |a: &[f64], b: &[f64]| {
                a.iter()
                    .zip(b)
                    .fold(0.0f64, |g, (a, b)| g.max((a - b).abs()))
            };
            groesste = groesste.max(erstes.as_deref().map_or(0.0, |e| unterschied(e, &w)));
            roh_groesste =
                roh_groesste.max(roh_erstes.as_deref().map_or(0.0, |e| unterschied(e, &roh)));
            erstes.get_or_insert(w);
            roh_erstes.get_or_insert(roh);
        }
        assert!(groesste <= 6.0, "das Bild wandert um {groesste} Stufen");
        assert!(
            roh_groesste > 60.0,
            "ohne Ausrichtung nur {roh_groesste} Stufen"
        );
    }

    /// Zwei bis vier Perioden des tiefsten starken Tons, höchstens 40 ms.
    #[test]
    fn das_fenster_zeigt_zwei_bis_vier_perioden() {
        for (hz, ms) in [
            (50.5, 40.0),
            (110.0, 20.0),
            (262.0, 10.0),
            (440.0, 5.0),
            (1000.0, 2.5),
        ] {
            let v = verlauf(48_000, 9_000, |t| {
                let x = 0.3 * sinus(hz, t) + 0.5 * sinus(3.0 * hz, t);
                [x, x]
            });
            let mut rechner = Rechner::neu(48_000);
            rechner.lade(&v);
            let mut nachlauf = Nachlauf::default();
            rechner.bild(&mut nachlauf, v.gesamt());
            assert_eq!(FENSTER_MS[nachlauf.stufe], ms, "Ton {hz}");
            let perioden = ms / 1000.0 * hz;
            assert!((2.0..4.0).contains(&perioden), "{hz} Hz: {perioden}");
        }
    }

    /// Länger sofort, kürzer erst, wenn es eine halbe Sekunde lang genügt.
    #[test]
    fn das_fenster_kuerzt_erst_nach_einer_halben_sekunde() {
        let mut n = Nachlauf::default();
        n.waehle_fenster(4, 1_000, 24_000);
        assert_eq!(n.stufe, 4);
        n.waehle_fenster(1, 2_000, 24_000);
        n.waehle_fenster(1, 25_000, 24_000);
        assert_eq!(n.stufe, 4, "noch keine halbe Sekunde");
        n.waehle_fenster(4, 25_500, 24_000);
        n.waehle_fenster(1, 26_000, 24_000);
        n.waehle_fenster(1, 27_000, 24_000);
        assert_eq!(n.stufe, 4, "der tiefe Ton war dazwischen wieder da");
        n.waehle_fenster(1, 50_000, 24_000);
        assert_eq!(n.stufe, 1);
    }

    /// Eine Spitze von einem Sample geht im langen Fenster nicht verloren.
    #[test]
    fn eine_kurze_spitze_bleibt_sichtbar() {
        let mut v = verlauf(48_000, 9_000, |t| [0.4 * sinus(50.0, t); 2]);
        for n in 9_000..9_800 {
            let x = if n == 9_300 {
                0.95
            } else {
                0.4 * sinus(50.0, f64::from(n) / 48_000.0)
            };
            v.nimm(&[x as f32; 2]);
        }
        let b = bild_von(48_000, &v);
        // Der Sinus reicht bis 0,4 / 0,95 · 127 = 53,5.
        assert_eq!(
            welle(&b)
                .into_iter()
                .filter(|w| *w > 54)
                .collect::<Vec<_>>(),
            [127]
        );
        assert_eq!(betraege(&b)[0], 0.95);
    }

    #[test]
    fn der_verlauf_gibt_die_juengsten_frames_auch_ueber_den_umlauf() {
        let mut v = Verlauf::neu();
        for n in 0..VERLAUF_FRAMES + 5 {
            v.nimm(&[n as f32, -(n as f32)]);
        }
        let mut aus = Vec::new();
        v.letzte(9, &mut aus);
        let soll: Vec<f32> = (VERLAUF_FRAMES - 4..VERLAUF_FRAMES + 5)
            .map(|n| n as f32)
            .collect();
        assert_eq!(aus.iter().map(|f| f[0]).collect::<Vec<_>>(), soll);
        v.nimm(&[f32::NAN, f32::INFINITY]);
        v.letzte(1, &mut aus);
        assert_eq!(aus, [[0.0, 0.0]]);
        assert_eq!(v.gesamt(), VERLAUF_FRAMES as u64 + 6);
    }
}
