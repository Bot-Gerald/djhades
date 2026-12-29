//! Das Schnipselgut von Kokytos: eine Aufnahme, fertig zum Lesen im Callback.
//!
//! Steuerpfad: Aus einem Stereo-Abschnitt entstehen einmal 16-Bit-PCM mit Schutzrändern (derselbe Lesekern wie bei den
//! Klangbänken), die Schnipsel mit ihrem erkannten Ton und die Sprungmarken des Zeitdehners. Danach ist alles
//! unveränderlich; der Callback liest nur. Der Abschnitt darf aus einer Datei kommen ([`mit_gut`]) oder schon im Speicher
//! liegen ([`Material::aus_abschnitt`]).
//!
//! Speicher: je Aufnahme höchstens die zwölf MiB eines Sequenzer-Clips (rund 32 s Stereo bei 48 kHz, hier halb so
//! viele Bytes), über alle geladenen Aufnahmen zusammen höchstens [`BYTES_MAX`].

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Mutex, OnceLock, Weak};

use crate::analyze::stimme::kern::{Stimmspur, Suchbereich, Tafeln};
use crate::audio::klangbank::{Auftrag, Kerntafel, TAKT};
use crate::decode::{GeteilterTrack, TrackPuffer};

/// So viele Frames geht die Aufnahme vorn und hinten im Kreis weiter: Der Umlauf einer Schleife blendet dadurch wie
/// jeder andere Schnitt, und der Lesekern steht nie am Rand.
pub const SCHUTZ: usize = 384;
/// So viele Schnipsel fasst eine Aufnahme.
pub const SCHNIPSEL_MAX: usize = 64;
/// Kürzer wird kein Schnipsel (Sekunden der Aufnahme).
pub const SCHNIPSEL_S_MIN: f64 = 0.01;
/// Abstand der Sprungmarken in Frames der Aufnahme.
pub const RASTER: usize = 256;
/// Alle geladenen Aufnahmen zusammen, samt Stimmspuren.
pub const BYTES_MAX: usize = 96 * 1024 * 1024;
const LAUT: f32 = 0.2;
/// Höchstens so weit wird eine leise Aufnahme angehoben (18 dB): Aus einer fast leeren Datei käme sonst nur Rauschen.
const ANHEBEN: f32 = 8.0;
/// Höchstens so weit gleicht die Spielart „Ton“ einen Schnipsel an die anderen an (12 dB).
const AUSGLEICH: f32 = 4.0;

/// Ein Schnipsel: `anfang..ende` in Frames der Aufnahme.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Schnipsel {
    pub anfang: u32,
    pub ende: u32,
    /// Der erkannte Ton (MIDI, gebrochen); 0 heißt: kein eindeutiger Ton.
    pub ton: f32,
    /// Faktor, mit dem ihn die Spielart „Ton“ spielt: Dort klingt jede gewählte Silbe gleich laut.
    pub ausgleich: f32,
}

/// Die Welle der Aufnahme: von den Grenzen und von der Geräterate unabhängig. Wer eine Grenze zieht, liest dieselbe.
#[derive(Debug)]
struct Welle {
    kennung: u32,
    /// Verschachtelt links/rechts; vorn und hinten [`SCHUTZ`] Frames mehr, im Kreis gelesen.
    pcm: Box<[i16]>,
    frames: u32,
    rate: f64,
    pegel: f32,
    /// Auf [`LAUT`] gebracht (jede Datei) oder im Pegel der Aufnahme.
    gestellt: bool,
    /// Je Rasterpunkt: so weit springt der Zeitdehner zurück und vor (Frames); 0 heißt: hier nicht.
    marken: Box<[[u16; 2]]>,
}

/// Die Aufnahme mit ihren Schnipseln.
#[derive(Debug)]
pub struct Material {
    /// Eindeutig je Welle, nie 0: Daran erkennt ein klingender Ton, dass seine Aufnahme gewechselt hat. Andere Grenzen
    /// an derselben Aufnahme lassen ihn weiterklingen.
    pub kennung: u32,
    welle: Arc<Welle>,
    pub frames: u32,
    pub rate: f64,
    /// Faktor von den 16-Bit-Werten zum Pegel, in dem die Aufnahme spielt.
    pub pegel: f32,
    schnipsel: Box<[Schnipsel]>,
}

/// Was die Wiedergabe „Stimme“ braucht: die zerlegte Aufnahme in der Geräterate.
pub struct Stimmgut {
    pub spur: Stimmspur,
    pub tafeln: Tafeln,
}

/// Wo die zerlegte Stimme einer Welle in einer Geräterate liegt, sobald es sie gibt. Alle Schnitte derselben Aufnahme
/// teilen ihn.
struct Stimmplatz {
    kennung: u32,
    fs: f32,
    stimme: OnceLock<Stimmgut>,
    unterwegs: AtomicBool,
}

pub struct Schnipselgut {
    material: Arc<Material>,
    platz: Arc<Stimmplatz>,
}

impl std::fmt::Debug for Schnipselgut {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Schnipselgut")
            .field("frames", &self.material.frames)
            .field("schnipsel", &self.material.schnipsel.len())
            .field("stimme", &self.platz.stimme.get().is_some())
            .finish()
    }
}

/// Der eine Lesekern für alle Aufnahmen (153 KB, im Steuerpfad gebaut).
fn kerntafel() -> &'static Kerntafel {
    static TAFEL: OnceLock<Kerntafel> = OnceLock::new();
    TAFEL.get_or_init(|| Kerntafel::bauen(2))
}

/// Ordnet Grenzen: die erste bei 0, aufsteigend, keine zu eng, höchstens [`SCHNIPSEL_MAX`].
pub fn geordnet(grenzen: &[u32], frames: u32, rate: f64) -> Vec<u32> {
    let eng = ((SCHNIPSEL_S_MIN * rate) as u32).max(1);
    let mut roh: Vec<u32> = grenzen.iter().copied().filter(|g| *g < frames).collect();
    roh.sort_unstable();
    let mut aus = vec![0u32];
    for g in roh {
        let letzte = aus.last().copied().unwrap_or(0);
        if g >= letzte.saturating_add(eng)
            && frames - g >= eng.min(frames)
            && aus.len() < SCHNIPSEL_MAX
        {
            aus.push(g);
        }
    }
    aus
}

impl Welle {
    fn aus_abschnitt(stereo: &[[f32; 2]], rate: u32) -> Result<Self, String> {
        if stereo.is_empty() || rate == 0 {
            return Err("Die Aufnahme ist leer".into());
        }
        let frames = u32::try_from(stereo.len()).map_err(|_| "Die Aufnahme ist zu lang")?;
        // Prüfen, bevor etwas angelegt wird.
        let bytes = (stereo.len() + 2 * SCHUTZ) * 4;
        if belegt() + bytes > BYTES_MAX {
            return Err(format!(
                "Kokytos hält höchstens {} MiB Aufnahmen zugleich; nimm eine weg oder kürze sie",
                BYTES_MAX / (1024 * 1024)
            ));
        }
        let spitze = stereo
            .iter()
            .flatten()
            .filter(|x| x.is_finite())
            .fold(0.0f32, |a, x| a.max(x.abs()))
            .max(1.0e-6);
        let faktor = 32_767.0 / spitze;
        let mut pcm = Vec::with_capacity((stereo.len() + 2 * SCHUTZ) * 2);
        // `SCHUTZ` Frames vor dem Anfang, einmal herum und noch einmal so viele dahinter.
        let versatz = stereo.len() - SCHUTZ % stereo.len();
        for i in 0..stereo.len() + 2 * SCHUTZ {
            for x in stereo[(i + versatz) % stereo.len()] {
                let x = if x.is_finite() { x * faktor } else { 0.0 };
                pcm.push(x.round().clamp(-32_767.0, 32_767.0) as i16);
            }
        }
        let mono: Vec<f32> = stereo
            .iter()
            .map(|[l, r]| {
                let m = 0.5 * (l + r);
                if m.is_finite() { m } else { 0.0 }
            })
            .collect();
        let rate = f64::from(rate);
        static ZAEHLER: AtomicU32 = AtomicU32::new(1);
        let _ = kerntafel();
        Ok(Self {
            kennung: ZAEHLER.fetch_add(1, Ordering::Relaxed).max(1),
            pcm: pcm.into_boxed_slice(),
            frames,
            rate,
            pegel: spitze / 32_767.0,
            gestellt: false,
            marken: sprungmarken(&mono, rate),
        })
    }

    /// Bringt die Aufnahme auf [`LAUT`]: Wer leise einsingt, spielt so laut wie einer, der eine fertige Schleife lädt.
    fn stelle_laut(&mut self) {
        let innen = &self.pcm[2 * SCHUTZ..self.pcm.len() - 2 * SCHUTZ];
        let effektiv = lauteste(innen, (0.4 * self.rate) as usize);
        let faktor = (LAUT / effektiv.max(1.0)).min(1.0 / 32_767.0);
        self.pegel = faktor.min(ANHEBEN * self.pegel);
        self.gestellt = true;
    }

    /// Womit die Spielart „Ton“ diesen Schnipsel spielt, damit er so laut ist wie jeder andere.
    fn ausgleich(&self, von: u32, bis: u32) -> f32 {
        let (von, bis) = (von as usize + SCHUTZ, bis as usize + SCHUTZ);
        let Some(pcm) = self.pcm.get(2 * von..2 * bis).filter(|_| self.gestellt) else {
            return 1.0;
        };
        let spitze = pcm.iter().fold(1u16, |a, x| a.max(x.unsigned_abs()));
        let effektiv = lauteste(pcm, (0.2 * self.rate) as usize);
        let faktor = (LAUT / effektiv.max(1.0)).min(1.0 / f32::from(spitze));
        (faktor / self.pegel).clamp(1.0 / AUSGLEICH, AUSGLEICH)
    }

    fn bytes(&self) -> usize {
        self.pcm.len() * 2 + self.marken.len() * 4
    }
}

impl Material {
    /// Aus einem fertigen Stereo-Abschnitt.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn aus_abschnitt(stereo: &[[f32; 2]], rate: u32, grenzen: &[u32]) -> Result<Self, String> {
        Ok(Self::aus_welle(
            Arc::new(Welle::aus_abschnitt(stereo, rate)?),
            grenzen,
            &[],
        ))
    }

    /// Dieselbe Welle mit diesen Grenzen: Nur die Töne der Schnipsel werden erkannt, und nur die, die es in `alte` noch
    /// nicht gibt.
    fn aus_welle(welle: Arc<Welle>, grenzen: &[u32], alte: &[Schnipsel]) -> Self {
        let anfaenge = geordnet(grenzen, welle.frames, welle.rate);
        let mono = |von: u32, bis: u32| -> Vec<f32> {
            let (von, bis) = (von as usize + SCHUTZ, bis as usize + SCHUTZ);
            welle.pcm[2 * von..2 * bis]
                .as_chunks::<2>()
                .0
                .iter()
                .map(|f| 0.5 * welle.pegel * (f32::from(f[0]) + f32::from(f[1])))
                .collect()
        };
        let schnipsel = anfaenge
            .iter()
            .enumerate()
            .map(|(i, a)| {
                let ende = anfaenge.get(i + 1).copied().unwrap_or(welle.frames);
                let bekannt = alte.iter().find(|s| (s.anfang, s.ende) == (*a, ende));
                bekannt.copied().unwrap_or_else(|| Schnipsel {
                    anfang: *a,
                    ende,
                    ton: erkannter_ton(&mono(*a, ende), welle.rate),
                    ausgleich: welle.ausgleich(*a, ende),
                })
            })
            .collect();
        Self {
            kennung: welle.kennung,
            frames: welle.frames,
            rate: welle.rate,
            pegel: welle.pegel,
            schnipsel,
            welle,
        }
    }

    /// Mindestens einer.
    #[inline]
    pub fn schnipsel(&self) -> &[Schnipsel] {
        &self.schnipsel
    }

    /// Callback: welcher Schnipsel die Stelle `q` enthält.
    #[inline]
    pub fn schnipsel_bei(&self, q: f64) -> usize {
        self.schnipsel
            .partition_point(|s| f64::from(s.anfang) <= q)
            .saturating_sub(1)
    }

    /// Callback: die Sprungweiten um die Stelle `p`, zurück und vor.
    #[inline]
    pub fn marke(&self, p: f64) -> [f64; 2] {
        let i = (p / RASTER as f64 + 0.5).max(0.0) as usize;
        self.welle
            .marken
            .get(i)
            .map_or([0.0; 2], |m| [f64::from(m[0]), f64::from(m[1])])
    }

    /// Callback: sechzehn Frames ab `p` lesen und auf `aus` addieren. `schritt` darf negativ sein (rückwärts);
    /// `g` läuft im Takt gerade von `g[0]` nach `g[1]`.
    #[inline]
    pub fn lies(&self, p: f64, schritt: f64, g: [f32; 2], aus: &mut [[f32; 2]; TAKT]) {
        let stelle = p + SCHUTZ as f64;
        if !(stelle >= 0.0 && stelle < (self.frames as usize + 2 * SCHUTZ) as f64) {
            return;
        }
        const EINS: f64 = 4_294_967_296.0;
        kerntafel().lies_takt(
            &self.welle.pcm,
            &Auftrag {
                stelle: (stelle * EINS) as u64,
                // Der Leser zählt mit Überlauf: Ein negativer Schritt steht im Zweierkomplement.
                schritt: (schritt * EINS) as i64 as u64,
                stufe: Kerntafel::stufe(schritt.abs()),
                g: [g[0]; 2],
                dg: [(g[1] - g[0]) * (1.0 / TAKT as f32); 2],
            },
            aus,
        );
    }
}

/// Die Rate, in der zerlegt wird: die des Geräts, begrenzt auf das, was die Stimmtafeln rechnen.
fn stimmrate(fs: f32) -> f32 {
    if fs.is_finite() {
        fs.clamp(8_000.0, 192_000.0)
    } else {
        48_000.0
    }
}

impl Stimmplatz {
    /// Der Platz dieser Welle in dieser Rate: ein vorhandener oder ein neuer.
    fn fuer(kennung: u32, fs: f32) -> Arc<Self> {
        let fs = stimmrate(fs);
        let mut ablage = ablage();
        ablage.1.retain(|p| p.strong_count() > 0);
        if let Some(platz) = ablage
            .1
            .iter()
            .filter_map(Weak::upgrade)
            .find(|p| p.kennung == kennung && p.fs == fs)
        {
            return platz;
        }
        let platz = Arc::new(Self {
            kennung,
            fs,
            stimme: OnceLock::new(),
            unterwegs: AtomicBool::new(false),
        });
        ablage.1.push(Arc::downgrade(&platz));
        platz
    }

    fn bytes(&self) -> usize {
        self.stimme.get().map_or(0, |s| {
            (s.spur.pcm.len() + s.spur.luft.len()) * 4
                + size_of_val(&s.spur.marken[..])
                + size_of_val(&s.spur.baender[..])
        })
    }
}

impl Schnipselgut {
    pub fn neu(material: Arc<Material>, fs: f32) -> Self {
        let platz = Stimmplatz::fuer(material.kennung, fs);
        Self { material, platz }
    }

    #[inline]
    pub fn material(&self) -> &Material {
        &self.material
    }

    /// Ob die Stimme für diese Geräterate zerlegt wird.
    pub fn passt_zu(&self, rate: u32) -> bool {
        self.platz.fs == stimmrate(rate as f32)
    }

    /// Callback: die zerlegte Stimme, sobald sie da ist.
    #[inline]
    pub fn stimme(&self) -> Option<&Stimmgut> {
        self.platz.stimme.get()
    }

    /// Steuerpfad: zerlegt die Aufnahme jetzt (Render) oder kehrt sofort um, wenn das schon geschehen ist.
    pub fn bereite_stimme(&self) {
        if self.platz.stimme.get().is_some() {
            return;
        }
        let m = &*self.material;
        let fs = self.platz.fs;
        let schritt = m.rate / f64::from(fs);
        let frames = (f64::from(m.frames) / schritt) as usize;
        let mut mono = Vec::with_capacity(frames + TAKT);
        let mut n = 0usize;
        while mono.len() < frames {
            let mut takt = [[0.0f32; 2]; TAKT];
            m.lies(n as f64 * schritt, schritt, [0.5 * m.pegel; 2], &mut takt);
            mono.extend(takt.iter().map(|[l, r]| l + r));
            n += TAKT;
        }
        mono.truncate(frames);
        let tafeln = Tafeln::neu(fs);
        if let Ok(spur) =
            Stimmspur::analysiere(&mono, fs, Suchbereich::default(), &tafeln, &mut |_| true)
        {
            let _ = self.platz.stimme.set(Stimmgut { spur, tafeln });
        }
    }
}

/// Live: zerlegt die Aufnahme auf einem eigenen Faden, einmal. Der klingende Ton merkt es am nächsten Anschlag.
pub fn wuensche_stimme(gut: &Arc<Schnipselgut>) {
    if gut.platz.stimme.get().is_some() || gut.platz.unterwegs.swap(true, Ordering::AcqRel) {
        return;
    }
    let gut = Arc::clone(gut);
    let gestartet = std::thread::Builder::new()
        .name("kokytos-stimme".into())
        .spawn(move || gut.bereite_stimme());
    if let Err(e) = gestartet {
        tracing::warn!("Kokytos: Stimme nicht zerlegt: {e}");
    }
}

/// Dieselbe Aufnahme: Zurück, Vor, ein zweites Laden und jede gezogene Grenze finden sie wieder.
#[derive(PartialEq)]
struct Schluessel {
    frames: usize,
    rate: u32,
    probe: u64,
}

type Ablage = (Vec<(Schluessel, Weak<Welle>)>, Vec<Weak<Stimmplatz>>);

static ABLAGE: Mutex<Ablage> = Mutex::new((Vec::new(), Vec::new()));

fn ablage() -> std::sync::MutexGuard<'static, Ablage> {
    ABLAGE.lock().unwrap_or_else(|p| p.into_inner())
}

/// Bytes aller lebenden Aufnahmen und Stimmspuren.
pub fn belegt() -> usize {
    let mut ablage = ablage();
    ablage.0.retain(|(_, w)| w.strong_count() > 0);
    ablage.1.retain(|p| p.strong_count() > 0);
    let wellen: usize = ablage
        .0
        .iter()
        .filter_map(|(_, w)| w.upgrade())
        .map(|w| w.bytes())
        .sum();
    let stimmen: usize = ablage
        .1
        .iter()
        .filter_map(Weak::upgrade)
        .map(|p| p.bytes())
        .sum();
    wellen + stimmen
}

/// Ein Fingerabdruck über viertausend Stellen der Aufnahme.
fn probe(puffer: &TrackPuffer) -> u64 {
    let n = puffer.frames();
    let mut h = 0xCBF2_9CE4_8422_2325u64;
    for k in 0..n.min(4_096) {
        let (l, r) = puffer.frame(k * n / n.min(4_096));
        for x in [l.to_bits(), r.to_bits()] {
            h = (h ^ u64::from(x)).wrapping_mul(0x0000_0100_0000_01B3);
        }
    }
    h
}

/// Der eine Weg vom geladenen Clip zum spielbaren Clip: dieselbe Datei, dazu das Schnipselgut in der Rate `fs`, auf
/// [`LAUT`] gebracht. `grenzen` zählen in Frames des Clips.
pub fn mit_gut(
    puffer: &GeteilterTrack,
    grenzen: &[u32],
    fs: f32,
) -> Result<GeteilterTrack, String> {
    let schluessel = Schluessel {
        frames: puffer.frames(),
        rate: puffer.abtastrate(),
        probe: probe(puffer),
    };
    let vorhanden = ablage()
        .0
        .iter()
        .find(|(s, _)| *s == schluessel)
        .and_then(|(_, w)| w.upgrade());
    let welle = match vorhanden {
        Some(w) => w,
        None => {
            let stereo: Vec<[f32; 2]> = (0..puffer.frames())
                .map(|i| puffer.frame(i).into())
                .collect();
            let mut w = Welle::aus_abschnitt(&stereo, puffer.abtastrate())?;
            w.stelle_laut();
            let w = Arc::new(w);
            ablage().0.push((schluessel, Arc::downgrade(&w)));
            w
        }
    };
    let material = Arc::new(Material::aus_welle(welle, grenzen, &[]));
    let gut = Arc::new(Schnipselgut::neu(material, fs));
    Ok(Arc::new(puffer.mit_schnipselgut(gut)))
}

/// Die geladene Aufnahme mit anderen Grenzen, solange eine Hand daran zieht: dieselbe Welle, dieselbe zerlegte Stimme.
/// `None`, wenn an diesem Clip kein Schnipselgut hängt.
pub fn mit_grenzen(alt: &TrackPuffer, grenzen: &[u32]) -> Option<GeteilterTrack> {
    let gut = alt.schnipselgut()?;
    let material = Material::aus_welle(
        Arc::clone(&gut.material.welle),
        grenzen,
        &gut.material.schnipsel,
    );
    let gut = Schnipselgut {
        material: Arc::new(material),
        platz: Arc::clone(&gut.platz),
    };
    Some(Arc::new(alt.mit_schnipselgut(Arc::new(gut))))
}

/// Dasselbe Material für eine andere Rate; ohne Schnipselgut bleibt der Clip, wie er ist. Hatte er seine Stimme schon,
/// zerlegt sie `sofort` (Render) oder ein eigener Faden (Gerätewechsel) neu.
pub fn fuer_rate(alt: &TrackPuffer, neu: GeteilterTrack, fs: f32, sofort: bool) -> GeteilterTrack {
    let Some(gut) = alt.schnipselgut() else {
        return neu;
    };
    let hatte_stimme = gut.platz.unterwegs.load(Ordering::Acquire) || gut.stimme().is_some();
    let gut = Arc::new(Schnipselgut::neu(Arc::clone(&gut.material), fs));
    if hatte_stimme && sofort {
        gut.bereite_stimme();
    } else if hatte_stimme {
        wuensche_stimme(&gut);
    }
    Arc::new(neu.mit_schnipselgut(gut))
}

/// Der Effektivwert der lautesten Strecke von `lang` Frames, gesucht in Schritten von einem Viertel; ein kürzeres Stück
/// zählt ganz. `pcm` ist Stereo, das Ergebnis steht auf der Skala der 16-Bit-Werte.
fn lauteste(pcm: &[i16], lang: usize) -> f32 {
    let teil = 2 * (lang / 4).max(1);
    let energie: Vec<f64> = pcm
        .chunks(teil)
        .map(|c| c.iter().map(|x| f64::from(*x).powi(2)).sum())
        .collect();
    let mittel = if energie.len() <= 4 {
        energie.iter().sum::<f64>() / pcm.len().max(1) as f64
    } else {
        let hoch = energie
            .windows(4)
            .map(|w| w.iter().sum::<f64>())
            .fold(0.0, f64::max);
        hoch / (4 * teil) as f64
    };
    mittel.sqrt() as f32
}

/// Der Ton eines Schnipsels (MIDI, gebrochen) aus der normierten Autokorrelation an drei Stellen; 0, wenn sie sich nicht
/// einig sind. Gerechnet auf etwa zwölf Kilohertz, 60 bis 1000 Hz.
fn erkannter_ton(mono: &[f32], rate: f64) -> f32 {
    let teiler = ((rate / 12_000.0).round() as usize).max(1);
    let x: Vec<f32> = mono
        .chunks_exact(teiler)
        .map(|c| c.iter().sum::<f32>() / teiler as f32)
        .collect();
    let fs = rate / teiler as f64;
    let (kurz, lang) = ((fs / 1000.0) as usize, (fs / 60.0) as usize);
    let fenster = (0.035 * fs) as usize;
    if x.len() < fenster + lang + 8 || kurz < 2 {
        return 0.0;
    }
    let platz = x.len() - fenster - lang - 2;
    let mut toene = Vec::with_capacity(3);
    for anteil in [0.2, 0.4, 0.6] {
        let ab = (platz as f64 * anteil) as usize;
        let a = &x[ab..ab + fenster];
        let ea: f32 = a.iter().map(|v| v * v).sum();
        if ea < 1.0e-6 * fenster as f32 {
            continue;
        }
        let guete = |l: usize| {
            let b = &x[ab + l..ab + l + fenster];
            let (mut ab, mut bb) = (0.0f32, 0.0f32);
            for (u, v) in a.iter().zip(b) {
                ab += u * v;
                bb += v * v;
            }
            ab / (ea * bb).sqrt().max(1.0e-9)
        };
        let werte: Vec<f32> = (kurz - 1..=lang + 1).map(guete).collect();
        let hoch = werte.iter().copied().fold(0.0f32, f32::max);
        if hoch < 0.75 {
            continue;
        }
        // Der kürzeste Gipfel, der fast so gut ist wie der beste: sonst gewänne die Oktave darunter.
        let gipfel = (1..werte.len() - 1).find(|i| {
            werte[*i] >= 0.9 * hoch && werte[*i] >= werte[i - 1] && werte[*i] >= werte[i + 1]
        });
        let Some(i) = gipfel else { continue };
        let (l, m, r) = (werte[i - 1], werte[i], werte[i + 1]);
        let n = l - 2.0 * m + r;
        let fein = if n.abs() > 1.0e-9 {
            (0.5 * (l - r) / n).clamp(-0.5, 0.5)
        } else {
            0.0
        };
        let periode = (kurz - 1 + i) as f64 + f64::from(fein);
        toene.push(69.0 + 12.0 * (fs / periode / 440.0).log2());
    }
    toene.sort_by(f64::total_cmp);
    match toene[..] {
        [a, b] if b - a < 0.6 => (0.5 * (a + b)) as f32,
        [a, b, c] if b - a < 0.6 || c - b < 0.6 => b as f32,
        _ => 0.0,
    }
}

/// Der eigene Zeitdehner rechnet seine Schnitte vorab: An jedem Rasterpunkt die Weite zwischen acht und
/// sechsundzwanzig Millisekunden, bei der die Welle sich selbst am ähnlichsten ist (normierte Korrelation über zehn
/// Millisekunden, erst grob auf jedem achten Frame, dann genau). Der Callback springt nur noch.
fn sprungmarken(mono: &[f32], rate: f64) -> Box<[[u16; 2]]> {
    const GROB: usize = 8;
    let weit = |s: f64| ((s * rate) as usize).max(GROB);
    let (kurz, lang, halb) = (weit(0.008), weit(0.026), weit(0.005));
    let grob: Vec<f32> = mono
        .chunks(GROB)
        .map(|c| c.iter().sum::<f32>() / GROB as f32)
        .collect();
    let gleich = |x: &[f32], a: usize, b: usize, halb: usize| -> f32 {
        let (Some(u), Some(v)) = (
            x.get(a.wrapping_sub(halb)..a.wrapping_add(halb)),
            x.get(b.wrapping_sub(halb)..b.wrapping_add(halb)),
        ) else {
            return -2.0;
        };
        let (mut uv, mut uu, mut vv) = (0.0f32, 0.0f32, 0.0f32);
        for (p, q) in u.iter().zip(v) {
            uv += p * q;
            uu += p * p;
            vv += q * q;
        }
        uv / (uu * vv).sqrt().max(1.0e-9)
    };
    let beste = |m: usize, vor: bool| -> u16 {
        let ziel = |mitte: usize, l: usize| {
            if vor {
                mitte + l
            } else {
                mitte.wrapping_sub(l)
            }
        };
        let (mut weite, mut hoch) = (0usize, -1.5f32);
        for l in kurz / GROB..=lang / GROB {
            let g = gleich(&grob, m / GROB, ziel(m / GROB, l), halb / GROB);
            if g > hoch {
                (weite, hoch) = (l * GROB, g);
            }
        }
        if weite == 0 {
            return 0; // am Rand: hier springt niemand
        }
        let (mut fein, mut hoch) = (weite, -1.5f32);
        for l in weite.saturating_sub(GROB).max(1)..=weite + GROB {
            let g = gleich(mono, m, ziel(m, l), halb);
            if g > hoch {
                (fein, hoch) = (l, g);
            }
        }
        fein.min(usize::from(u16::MAX)) as u16
    };
    (0..=mono.len() / RASTER)
        .map(|i| [beste(i * RASTER, false), beste(i * RASTER, true)])
        .collect()
}
