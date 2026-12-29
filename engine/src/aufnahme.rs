//! Master-Aufnahme als WAV.
//!
//! Steuer-Pfad. Der Callback schiebt nur Samples in einen Ringbuffer;
//! geschrieben wird auf einem eigenen Thread. Datei-I/O im Callback wäre verboten,
//! und ein hängender Schreibvorgang würde die Ausgabe reissen.
//!
//! Bei vollem Puffer werden Samples verworfen, niemals gewartet.

use std::fs::{File, OpenOptions};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

mod pruefung;
pub use pruefung::{Pruefauftrag, pruefe_geschlossen, teildateien};

/// Zwei Sekunden decken die üblichen Aussetzer des Betriebssystems ab und kosten
/// bei 48 kHz Stereo in `f32` rund 768 KB. Angelegt wird er in `audio/mod.rs` beim
/// Start des Streams — hier steht nur die Begründung.
pub const PUFFER_SEKUNDEN: usize = 2;

const KOPF_AUFFRISCHUNG_S: u64 = 5;

/// Grösse des RIFF-Kopfes in Byte.
const KOPF_BYTES: u64 = 44;

/// Ab hier wird eine neue Datei begonnen.
///
/// RIFF speichert Chunk-Grössen als `u32`; bei 4 GiB laufen sie über und die Datei
/// wird unlesbar. Bei 48 kHz Stereo in `f32` ist das nach 3 h 14 min erreicht — bei
/// einem langen Set also durchaus.
const MAX_BYTES: u64 = 3_800 * 1024 * 1024;

/// Wie viele Samples der Schreib-Thread hoechstens auf einmal aus dem Ring
/// holt, bevor der Deckel auf ganze Frames gerundet wird.
const BLOCK_SAMPLES: usize = 8192;

/// Der Deckel eines Leseblocks — immer ein Vielfaches der Kanalzahl.
///
/// Der Schreib-Thread zaehlt seine Frames als `block.len() / kanaele`, und das ist
/// eine Integer-Division: Endet ein Block mitten in einem Frame, faellt der
/// Bruchteil unter den Tisch. Bei 8192 und sechs Kanaelen ist das kein
/// Randfall, sondern der Normalfall — 8192 mod 6 = 2, also verliert jeder volle
/// Block ein Drittel Frame.
const fn blockdeckel(kanaele: usize) -> usize {
    let k = if kanaele == 0 { 1 } else { kanaele };
    let voll = BLOCK_SAMPLES - BLOCK_SAMPLES % k;
    if voll < k { k } else { voll }
}

/// Zaehlt ganze Frames ueber Blockgrenzen hinweg.
///
/// Der Schreib-Thread bekommt Samples, keine Frames. Wie viele in einem Block
/// liegen, entscheidet der Deckel (siehe [`blockdeckel`]) — oder der Ring, wenn er
/// leerlaeuft.
struct Framezaehler {
    kanaele: u64,
    rest: u64,
}

impl Framezaehler {
    fn neu(kanaele: u16) -> Self {
        Self {
            // `max(1)`: Eine Division durch null waere ein Panic.
            kanaele: u64::from(kanaele.max(1)),
            rest: 0,
        }
    }

    /// Nimmt einen Block von `samples` Werten und gibt die Frames zurueck,
    /// die damit vollstaendig sind.
    fn nimm(&mut self, samples: usize) -> u64 {
        let roh = self.rest + samples as u64;
        self.rest = roh % self.kanaele;
        roh / self.kanaele
    }
}

#[derive(Debug, Default)]
pub struct Aufnahmestatus {
    pub laeuft: AtomicBool,
    /// Positiv ausschließlich nach dem tatsächlichen erfolgreichen Join.
    pub(crate) schreiber_beendet: AtomicBool,
    pub frames: AtomicU64,
    pub dateien: AtomicU64,
    /// Warum der Schreiber aufgehört hat, bevor jemand ihn anhielt.
    ///
    /// Ein `Mutex` ist hier erlaubt: Diesen Status sieht der Audio-Callback nie.
    pub fehler: Mutex<Option<String>>,
}

impl Aufnahmestatus {
    /// Merkt sich den ersten Grund. Ein zweiter Fehler ist meistens die
    /// Folge des ersten; die erste Ursache ist die, nach der man sucht.
    fn merke_fehler(&self, grund: String) {
        let mut halter = self
            .fehler
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        if halter.is_none() {
            *halter = Some(grund);
        }
    }

    /// Warum der Schreiber aufgehört hat, falls er es tat.
    pub fn fehler(&self) -> Option<String> {
        self.fehler
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .clone()
    }
}

/// Trägt den Lese-Griff in den Schreib-Thread — und bringt ihn zurück, auch wenn
/// der Thread nie läuft.
///
/// Der Ringbuffer bleibt über die ganze Laufzeit derselbe; sein Lese-Griff wandert
/// nur hin und her.
struct Griffhalter {
    griff: Option<rtrb::Consumer<f32>>,
    rueckgabe: std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
}

impl Drop for Griffhalter {
    fn drop(&mut self) {
        if let Some(g) = self.griff.take() {
            // Kein `expect`: Ist der Empfänger weg (die Engine fährt
            // herunter), gibt es nichts mehr zurückzugeben.
            let _ = self.rueckgabe.send(g);
        }
    }
}

/// Ein WAV-Schreiber für 32-Bit-Float.
///
/// Ein WAV-Kopf im Projekt, nicht zwei — eine zweite Fassung wäre eine zweite
/// Gelegenheit, ein Feld im RIFF-Kopf falsch zu setzen, und der Fehler wäre erst an
/// einer Datei zu merken, die kein Abspieler mag.
///
/// Er ist auf Mitschreiben ausgelegt (er frischt die Grössenangaben alle
/// fünf Sekunden auf); für einen fertigen Puffer ist das eine Auffrischung
/// zu viel und schadet nicht.
pub(crate) struct WavSchreiber {
    datei: File,
    /// Nach wie vielen Datenbytes dieser Schreiber aufgibt — nur für Tests.
    ///
    /// Der Kopf gelingt, das Datenschreiben scheitert. Ein echter I/O-Fehler ist auf
    /// einer gesunden Platte nicht herstellbar, und ohne ihn liesse sich der ganze
    /// Fehlerpfad nur behaupten.
    #[cfg(test)]
    grenze: Option<u64>,
    abtastrate: u32,
    kanaele: u16,
    /// Wie breit ein Sample auf der Platte ist: 32 (Float), 24 oder 16.
    ///
    /// Die Aufnahme benutzt immer 32 — sie klemmt nicht und dithert nicht. Die Zahl
    /// kommt vom Export, der sein Bitformat ausdrücklich wählt.
    bits: u16,
    daten_bytes: u64,
    /// Nie auf die Platte zwingen ([`Self::fluechtig`]).
    fluechtig: bool,
}

impl WavSchreiber {
    pub(crate) fn neu(pfad: &Path, abtastrate: u32, kanaele: u16) -> std::io::Result<Self> {
        Self::neu_mit_bits(pfad, abtastrate, kanaele, 32)
    }

    /// Derselbe Schreiber mit ausdrücklicher Bitbreite.
    ///
    /// 32 ist IEEE-Float (`fmt`-Tag 3); 24 und 16 sind Ganzzahl-PCM (Tag 1),
    /// zweierkomplement und little-endian — genau das, was jeder Abspieler und jeder
    /// Encoder erwartet. Alles andere wird zu 32: Ein unbekanntes Format darf keine
    /// unlesbare Datei ergeben.
    pub(crate) fn neu_mit_bits(
        pfad: &Path,
        abtastrate: u32,
        kanaele: u16,
        bits: u16,
    ) -> std::io::Result<Self> {
        if let Some(ordner) = pfad.parent() {
            std::fs::create_dir_all(ordner)?;
        }
        Self::auf(File::create(pfad)?, abtastrate, kanaele, bits, false)
    }

    /// Für eine Hörprobe, die gleich die nächste ablöst: Windows hält sie im Arbeitsspeicher und schreibt sie möglichst
    /// nie auf die Platte. Beim Drehen am Regler entstehen mehrere je Sekunde.
    pub(crate) fn fluechtig(pfad: &Path, abtastrate: u32, kanaele: u16) -> std::io::Result<Self> {
        if let Some(ordner) = pfad.parent() {
            std::fs::create_dir_all(ordner)?;
        }
        let mut wie = File::options();
        wie.write(true).create(true).truncate(true);
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt as _;
            const FILE_ATTRIBUTE_TEMPORARY: u32 = 0x100;
            wie.attributes(FILE_ATTRIBUTE_TEMPORARY);
        }
        Self::auf(wie.open(pfad)?, abtastrate, kanaele, 32, true)
    }

    fn auf(
        datei: File,
        abtastrate: u32,
        kanaele: u16,
        bits: u16,
        fluechtig: bool,
    ) -> std::io::Result<Self> {
        let mut s = Self {
            datei,
            abtastrate,
            kanaele,
            bits: match bits {
                16 | 24 => bits,
                _ => 32,
            },
            daten_bytes: 0,
            fluechtig,
            #[cfg(test)]
            grenze: None,
        };
        s.schreibe_kopf()?;
        Ok(s)
    }

    /// Wie viele Byte ein Sample auf der Platte belegt.
    fn bytes_pro_sample(&self) -> usize {
        usize::from(self.bits / 8)
    }

    /// Schreibt den RIFF-Kopf mit den aktuellen Grössen.
    ///
    /// Format 3 ist IEEE-Float. Damit bleiben Werte über 1,0 erhalten — im Aufnahmepfad
    /// wird nicht geklemmt und nicht gedithert, das ist Sache des Exports.
    fn schreibe_kopf(&mut self) -> std::io::Result<()> {
        let bytes_pro_sample = self.bits / 8;
        let blockausrichtung = self.kanaele * bytes_pro_sample;
        let byterate = self.abtastrate * u32::from(blockausrichtung);
        // 3 = IEEE-Float, 1 = Ganzzahl-PCM.
        let tag: u16 = if self.bits == 32 { 3 } else { 1 };
        let daten = u32::try_from(self.daten_bytes).unwrap_or(u32::MAX);
        let riff = daten.saturating_add(36);

        let mut k = Vec::with_capacity(KOPF_BYTES as usize);
        k.extend_from_slice(b"RIFF");
        k.extend_from_slice(&riff.to_le_bytes());
        k.extend_from_slice(b"WAVE");
        k.extend_from_slice(b"fmt ");
        k.extend_from_slice(&16u32.to_le_bytes()); // Länge des fmt-Blocks
        k.extend_from_slice(&tag.to_le_bytes());
        k.extend_from_slice(&self.kanaele.to_le_bytes());
        k.extend_from_slice(&self.abtastrate.to_le_bytes());
        k.extend_from_slice(&byterate.to_le_bytes());
        k.extend_from_slice(&blockausrichtung.to_le_bytes());
        k.extend_from_slice(&self.bits.to_le_bytes());
        k.extend_from_slice(b"data");
        k.extend_from_slice(&daten.to_le_bytes());
        debug_assert_eq!(k.len() as u64, KOPF_BYTES);

        let stand = self.datei.stream_position()?;
        self.datei.seek(SeekFrom::Start(0))?;
        self.datei.write_all(&k)?;
        // Ans Ende zurück, sonst überschreibt der nächste Block den Kopf.
        self.datei.seek(SeekFrom::Start(stand.max(KOPF_BYTES)))?;
        Ok(())
    }

    /// Lässt diesen Schreiber nach `bytes` Datenbytes aufgeben. Nur für
    /// Tests — siehe [`WavSchreiber::grenze`].
    #[cfg(test)]
    pub(crate) fn mit_grenze(mut self, bytes: u64) -> Self {
        self.grenze = Some(bytes);
        self
    }

    pub(crate) fn schreibe(&mut self, samples: &[f32]) -> std::io::Result<()> {
        // Die Naht. Sie steht vor dem Schreiben: Der Kopf ist dann schon auf der Platte,
        // die Daten sind es nie (44 Byte Datei, null Frames).
        let breite = self.bytes_pro_sample();
        #[cfg(test)]
        if let Some(g) = self.grenze
            && self.daten_bytes + (samples.len() * breite) as u64 > g
        {
            return Err(std::io::Error::other("Testgrenze erreicht"));
        }
        let mut roh = Vec::with_capacity(samples.len() * breite);
        match self.bits {
            32 => {
                for &x in samples {
                    roh.extend_from_slice(&x.to_le_bytes());
                }
            }
            24 => {
                for &x in samples {
                    let n = ganzzahl(x, 23);
                    roh.extend_from_slice(&n.to_le_bytes()[..3]);
                }
            }
            _ => {
                for &x in samples {
                    let n = ganzzahl(x, 15) as i16;
                    roh.extend_from_slice(&n.to_le_bytes());
                }
            }
        }
        self.datei.write_all(&roh)?;
        self.daten_bytes += roh.len() as u64;
        Ok(())
    }

    /// Grössen auffrischen und auf die Platte durchschreiben.
    pub(crate) fn sichere(&mut self) -> std::io::Result<()> {
        self.schreibe_kopf()?;
        if self.fluechtig {
            return Ok(());
        }
        self.datei.sync_data()
    }

    fn bytes(&self) -> u64 {
        self.daten_bytes
    }
}

impl Drop for WavSchreiber {
    fn drop(&mut self) {
        // Auch bei einem Abbruch muss der Kopf stimmen.
        let _ = self.sichere();
    }
}

/// Ein `f32` auf ein Ganzzahlraster mit `bruch` Nachkommabits.
///
/// Dieselbe Rechnung wie `flac::quantisiere` — Skala 2^bruch, gerundet, und
/// danach geklemmt. Geklemmt wird *nach* dem Runden: `0,99999994 · 2²³` rundet auf
/// 8 388 608 und wäre damit genau ein Schritt zu gross.
fn ganzzahl(wert: f32, bruch: u32) -> i32 {
    if !wert.is_finite() {
        return 0;
    }
    let skala = (1u32 << bruch) as f32;
    let hoechst = (1i32 << bruch) - 1;
    let tiefst = -(1i32 << bruch);
    let n = (wert * skala).round();
    if n >= hoechst as f32 {
        return hoechst;
    }
    if n <= tiefst as f32 {
        return tiefst;
    }
    n as i32
}

/// Der Datenordner aus `HADES_DATEN`, sonst `daten/`.
///
/// Einmal am Eingang gelesen, dann durchgereicht. Die Funktionen darunter
/// bekommen den Ordner als Parameter statt ihn selbst aus der Umgebung zu holen —
/// die Umgebung ist prozessweit, und Tests, die sie setzen, laufen parallel.
fn daten_ordner() -> PathBuf {
    crate::orte::daten()
}

/// Wo die Markendateien liegen. Über `HADES_DATEN` umstellbar.
///
/// Bewusst nicht neben der WAV.
fn marken_ordner_in(daten: &Path) -> PathBuf {
    daten.join("aufnahmen-marken")
}

/// Der Name der Markendatei zu einer Aufnahme: `mein-set.wav` → `mein-set.txt`,
/// im Markenordner unter dem angegebenen Datenordner.
pub fn marken_datei_in(daten: &Path, wav: &Path) -> PathBuf {
    let stamm = wav
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "aufnahme".to_string());
    marken_ordner_in(daten).join(format!("{stamm}.txt"))
}

/// Schreibt eine Marke: Zeitstempel plus was gerade läuft.
///
/// Was das löst. `recStart`/`recStop` ergeben eine durchgehende Datei. Wer
/// daraus hinterher einzelne Stücke schneiden will, sucht die Übergänge von Hand —
/// bei zwei Stunden Set ist das ein Abend.
pub fn schreibe_marke(
    wav: &Path,
    frames: u64,
    abtastrate: u32,
    was: &str,
) -> std::io::Result<PathBuf> {
    schreibe_marke_in(&daten_ordner(), wav, frames, abtastrate, was)
}

/// Wie [`schreibe_marke`], aber mit ausdrücklichem Datenordner — so prüfen
/// die Tests, ohne an der Umgebung zu drehen.
pub fn schreibe_marke_in(
    daten: &Path,
    wav: &Path,
    frames: u64,
    abtastrate: u32,
    was: &str,
) -> std::io::Result<PathBuf> {
    let ziel = marken_datei_in(daten, wav);
    if let Some(ordner) = ziel.parent() {
        std::fs::create_dir_all(ordner)?;
    }
    let zeile = format!("{}  {}\n", zeitstempel(frames, abtastrate), was);
    let mut datei = OpenOptions::new().create(true).append(true).open(&ziel)?;
    datei.write_all(zeile.as_bytes())?;
    Ok(ziel)
}

/// Frames seit Aufnahmebeginn als `h:mm:ss.mmm`.
///
/// Aus Frames gerechnet, nicht aus der Uhr: Die Aufnahme ist die Zeitbasis. Eine
/// Wanduhr liefe auseinander, sobald das Gerät wechselt oder ein Xrun Samples
/// verschluckt.
pub fn zeitstempel(frames: u64, abtastrate: u32) -> String {
    if abtastrate == 0 {
        return "0:00:00.000".to_string();
    }
    let ms_gesamt = frames * 1000 / u64::from(abtastrate);
    let ms = ms_gesamt % 1000;
    let s_gesamt = ms_gesamt / 1000;
    let (h, m, s) = (s_gesamt / 3600, (s_gesamt / 60) % 60, s_gesamt % 60);
    format!("{h}:{m:02}:{s:02}.{ms:03}")
}

/// Der Griff zur laufenden Aufnahme.
pub struct Aufnahme {
    pub status: Arc<Aufnahmestatus>,
    /// Sagt dem Schreib-Thread, dass Schluss ist.
    ende: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    pfad: PathBuf,
    abtastrate: u32,
    kanaele: u16,
}

#[cfg(test)]
#[derive(Default)]
struct Schreibprobe {
    daten_grenze: Option<u64>,
    teilgrenze: Option<u64>,
    abschluss: Option<AbschlussProbe>,
}

#[cfg(test)]
struct AbschlussProbe {
    angekommen: std::sync::mpsc::Sender<()>,
    weiter: std::sync::mpsc::Receiver<()>,
    alter_leerabschluss: bool,
}

impl Aufnahme {
    /// Startet die Aufnahme und gibt den Sende-Griff für den Callback zurück.
    ///
    /// Der Ringbuffer wird hier angelegt — im Callback wäre die Allokation verboten.
    pub fn starte(
        pfad: &Path,
        abtastrate: u32,
        kanaele: u16,
        empfaenger: rtrb::Consumer<f32>,
        rueckgabe: std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
    ) -> std::io::Result<Self> {
        Self::starte_intern(
            pfad,
            abtastrate,
            kanaele,
            empfaenger,
            rueckgabe,
            #[cfg(test)]
            Schreibprobe::default(),
        )
    }

    /// Wie [`Aufnahme::starte`], aber der Schreiber gibt nach `grenze` Datenbytes auf —
    /// nur für Tests.
    #[cfg(test)]
    pub(crate) fn starte_mit_grenze(
        pfad: &Path,
        abtastrate: u32,
        kanaele: u16,
        empfaenger: rtrb::Consumer<f32>,
        rueckgabe: std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
        grenze: u64,
    ) -> std::io::Result<Self> {
        Self::starte_intern(
            pfad,
            abtastrate,
            kanaele,
            empfaenger,
            rueckgabe,
            Schreibprobe {
                daten_grenze: Some(grenze),
                ..Default::default()
            },
        )
    }

    /// Wie [`Aufnahme::starte`], aber der Teilwechsel kommt schon nach
    /// `teilgrenze` Datenbytes statt nach [`MAX_BYTES`] — nur für Tests.
    ///
    /// 3,8 GiB lassen sich in einem Test nicht schreiben, und ein Test, der
    /// den Wechsel nie auslöst, belegt über ihn nichts. Ausserhalb von
    /// `cfg(test)` gibt es diesen Weg nicht; die Grenze selbst bleibt eine
    /// Konstante.
    #[cfg(test)]
    pub(crate) fn starte_mit_teilgrenze(
        pfad: &Path,
        abtastrate: u32,
        kanaele: u16,
        empfaenger: rtrb::Consumer<f32>,
        rueckgabe: std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
        teilgrenze: u64,
    ) -> std::io::Result<Self> {
        Self::starte_intern(
            pfad,
            abtastrate,
            kanaele,
            empfaenger,
            rueckgabe,
            Schreibprobe {
                teilgrenze: Some(teilgrenze),
                ..Default::default()
            },
        )
    }

    fn starte_intern(
        pfad: &Path,
        abtastrate: u32,
        kanaele: u16,
        empfaenger: rtrb::Consumer<f32>,
        rueckgabe: std::sync::mpsc::Sender<rtrb::Consumer<f32>>,
        #[cfg(test)] probe: Schreibprobe,
    ) -> std::io::Result<Self> {
        let status = Arc::new(Aufnahmestatus::default());
        let ende = Arc::new(AtomicBool::new(false));
        status.laeuft.store(true, Ordering::Relaxed);

        // Der Griff geht sofort in seinen Halter — vor der ersten Zeile, die scheitern
        // kann. Ab hier führt jeder Weg aus dieser Funktion über sein `Drop`, und der
        // schickt ihn zurück.
        let mut halter = Griffhalter {
            griff: Some(empfaenger),
            rueckgabe,
        };

        let schreiber = WavSchreiber::neu(pfad, abtastrate, kanaele)?;
        #[cfg(test)]
        let schreiber = match probe.daten_grenze {
            Some(g) => schreiber.mit_grenze(g),
            None => schreiber,
        };
        // Erst hier `mut`: Der Thread tauscht ihn beim Ueberlauf aus. Ein
        // `mut` weiter oben waere im Testbau eines zu viel.
        let mut schreiber = schreiber;
        status.dateien.store(1, Ordering::Relaxed);

        // Ab wann eine neue Datei beginnt. Im Ernstfall die Konstante, im
        // Test wahlweise eine winzige Grenze — sonst bliebe der Wechsel
        // unbelegt (siehe [`Aufnahme::starte_mit_teilgrenze`]).
        #[cfg(test)]
        let teil_bytes = probe.teilgrenze.unwrap_or(MAX_BYTES);
        #[cfg(test)]
        let alter_leerabschluss = probe
            .abschluss
            .as_ref()
            .is_some_and(|p| p.alter_leerabschluss);
        #[cfg(test)]
        let mut abschlussprobe = probe.abschluss;
        #[cfg(not(test))]
        let teil_bytes = MAX_BYTES;

        let s = Arc::clone(&status);
        let e = Arc::clone(&ende);
        let basis = pfad.to_path_buf();
        let thread = std::thread::Builder::new()
            .name("hades-aufnahme".to_string())
            .spawn(move || {
                // Der Halter wandert mit in den Thread. Scheitert schon das
                // Starten, wird die Closure fallengelassen — und derselbe
                // `Drop` schickt den Griff zurueck.
                let empfaenger = halter
                    .griff
                    .as_mut()
                    .expect("der Halter traegt den Griff beim Start");
                // Ganze Frames je Block, sonst driftet der Zaehler
                // darunter (siehe `blockdeckel`).
                let deckel = blockdeckel(usize::from(kanaele.max(1)));
                let mut block = Vec::with_capacity(deckel);
                let mut teil = 1u64;
                let mut seit_sicherung = 0u64;
                // Traegt einen Frame, der an einer Blockgrenze angebrochen
                // bleibt, in den naechsten Block hinueber.
                let mut zaehler = Framezaehler::neu(kanaele);

                loop {
                    block.clear();
                    while block.len() < deckel {
                        match empfaenger.pop() {
                            Ok(x) => block.push(x),
                            Err(_) => break,
                        }
                    }

                    if block.is_empty() {
                        #[cfg(test)]
                        if let Some(probe) = abschlussprobe.take() {
                            probe
                                .angekommen
                                .send(())
                                .expect("echte leere Ringlesung melden");
                            probe
                                .weiter
                                .recv_timeout(std::time::Duration::from_secs(10))
                                .expect("echten Writer nach leerer Ringlesung fortsetzen");
                        }
                        // Erst dessen Acquire publiziert den abgeschlossenen Producer; danach den echten
                        // Tail erneut leer lesen.
                        #[cfg(not(test))]
                        let beendet = e.load(Ordering::Acquire) && empfaenger.slots() == 0;
                        #[cfg(test)]
                        let beendet = if alter_leerabschluss {
                            e.load(Ordering::Relaxed)
                        } else {
                            e.load(Ordering::Acquire) && empfaenger.slots() == 0
                        };
                        if beendet {
                            break;
                        }
                        // Nichts zu tun — kurz schlafen. Das ist der
                        // Schreib-Thread, nicht der Callback: hier ist
                        // Warten erlaubt.
                        std::thread::sleep(std::time::Duration::from_millis(10));
                        continue;
                    }

                    if let Err(fehler) = schreiber.schreibe(&block) {
                        s.merke_fehler(format!("Schreiben fehlgeschlagen: {fehler}"));
                        break;
                    }
                    // Ueber die Blockgrenze hinweg (siehe
                    // [`Framezaehler`]): Ein Block, der endet, weil der Ring
                    // mitten in einem Frame leerlief, darf diesen Frame
                    // nicht verschlucken. Er steht in der Datei, also
                    // gehoert er in die Zahl.
                    let frames = zaehler.nimm(block.len());
                    s.frames.fetch_add(frames, Ordering::Relaxed);
                    seit_sicherung += frames;

                    if seit_sicherung >= u64::from(abtastrate) * KOPF_AUFFRISCHUNG_S {
                        seit_sicherung = 0;
                        let _ = schreiber.sichere();
                    }

                    // Vor der 4-GiB-Grenze eine neue Datei beginnen — aber nur auf einer
                    // Framegrenze.
                    //
                    // `zaehler.rest` ist der angebrochene Frame aus [`Framezaehler`].
                    if zaehler.rest == 0 && schreiber.bytes() >= teil_bytes {
                        teil += 1;
                        let neuer = naechster_teil(&basis, teil);
                        match WavSchreiber::neu(&neuer, abtastrate, kanaele) {
                            Ok(n) => {
                                schreiber = n;
                                s.dateien.fetch_add(1, Ordering::Relaxed);
                            }
                            // Lässt sich die Folgedatei nicht anlegen, endet die Aufnahme sauber statt Daten
                            // zu verlieren — und sagt auch das.
                            Err(fehler) => {
                                s.merke_fehler(format!(
                                    "Folgedatei {} nicht anlegbar: {fehler}",
                                    neuer.display()
                                ));
                                break;
                            }
                        }
                    }
                }
                if let Err(fehler) = schreiber.sichere() {
                    s.merke_fehler(format!("Kopf nicht gesichert: {fehler}"));
                }
                s.laeuft.store(false, Ordering::Relaxed);
                // Den Lese-Griff gibt der `Griffhalter` zurueck, wenn er hier
                // fallengelassen wird. Der Ringbuffer bleibt ueber die ganze
                // Laufzeit derselbe, damit im Callback nie einer stirbt.
                drop(halter);
            })?;

        Ok(Self {
            status,
            ende,
            thread: Some(thread),
            pfad: pfad.to_path_buf(),
            abtastrate,
            kanaele,
        })
    }

    pub fn pfad(&self) -> &Path {
        &self.pfad
    }

    /// Sollzustand erst nach dem Join vervollständigen: der letzte Ringrest zählt mit.
    pub fn beende_mit_pruefauftrag(self) -> (Result<(), String>, Pruefauftrag) {
        let status = Arc::clone(&self.status);
        let basis = self.pfad.clone();
        let abtastrate = self.abtastrate;
        let kanaele = self.kanaele;
        let ende = self.beende();
        let auftrag = Pruefauftrag {
            dateien: teildateien(&basis, status.dateien.load(Ordering::Acquire)),
            frames: status.frames.load(Ordering::Acquire),
            abtastrate,
            kanaele,
        };
        (ende, auftrag)
    }

    /// Hält an und wartet, bis der Rest geschrieben ist.
    ///
    /// Gibt zurück, ob dabei etwas schiefging.
    pub fn beende(mut self) -> Result<(), String> {
        self.ende.store(true, Ordering::Release);
        let beendet = self.thread.take().is_some_and(|t| t.join().is_ok());
        self.status
            .schreiber_beendet
            .store(beendet, Ordering::Release);
        if !beendet {
            return Err(format!(
                "{}: Writerende nicht bestätigt",
                self.pfad.display()
            ));
        }
        // Nach dem `join` gelesen, nicht davor: Der letzte Block und das
        // Sichern des Kopfes können selbst noch scheitern.
        match self.status.fehler() {
            Some(grund) => Err(format!("{}: {grund}", self.pfad.display())),
            None => Ok(()),
        }
    }
}

impl Drop for Aufnahme {
    fn drop(&mut self) {
        self.ende.store(true, Ordering::Release);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Der Dateiname der Mikrofonspur zu einer Aufnahme: `mein-set.wav` →
/// `mein-set-mikro.wav`.
///
/// Eine Ableitung und kein zweiter Name im Befehl. `recStart` trägt einen
/// Namen; hätte es zwei, wären zwei Aufnahmen desselben Moments unter verschiedenen
/// Namen möglich, und niemand fände sie hinterher wieder zusammen.
pub fn mikro_pfad(basis: &Path) -> PathBuf {
    mit_beiname(basis, "-mikro")
}

/// Dasselbe für den Ton anderer Programme: `ruf.wav` → `ruf-rechner.wav`. Am Namen erkennt die Liste der eigenen Aufnahmen,
/// woher sie kommt.
pub fn rechner_pfad(basis: &Path) -> PathBuf {
    mit_beiname(basis, "-rechner")
}

fn mit_beiname(basis: &Path, beiname: &str) -> PathBuf {
    let stamm = basis
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "aufnahme".to_string());
    let endung = basis
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "wav".to_string());
    basis.with_file_name(format!("{stamm}{beiname}.{endung}"))
}

/// Macht eine geschlossene Aufnahme in 32-Bit-Fließkomma um diesen Faktor lauter oder leiser. Bis auf die letzte Stelle der
/// Zahl geht dabei nichts verloren.
pub(crate) fn stelle_pegel(pfad: &Path, faktor: f32) -> std::io::Result<()> {
    let mut datei = OpenOptions::new().read(true).write(true).open(pfad)?;
    let mut stelle = KOPF_BYTES;
    let ende = datei.metadata()?.len();
    let mut block = vec![0u8; 1 << 18];
    while stelle + 4 <= ende {
        let n = usize::try_from(ende - stelle)
            .unwrap_or(usize::MAX)
            .min(block.len());
        let teil = &mut block[..n - n % 4];
        datei.seek(SeekFrom::Start(stelle))?;
        datei.read_exact(teil)?;
        for sample in teil.as_chunks_mut::<4>().0 {
            *sample = (f32::from_le_bytes(*sample) * faktor).to_le_bytes();
        }
        datei.seek(SeekFrom::Start(stelle))?;
        datei.write_all(teil)?;
        stelle += teil.len() as u64;
    }
    Ok(())
}

/// Der Dateiname für den nächsten Teil: `mix.wav` → `mix.002.wav`.
fn naechster_teil(basis: &Path, teil: u64) -> PathBuf {
    let stamm = basis
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "aufnahme".to_string());
    let endung = basis
        .extension()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_else(|| "wav".to_string());
    basis.with_file_name(format!("{stamm}.{teil:03}.{endung}"))
}

#[cfg(test)]
mod marken_tests {
    use super::*;

    #[test]
    fn writerpanic_und_fehlender_originalhandle_sind_kein_positives_aufnahmeende() {
        for panic in [true, false] {
            let ordner = crate::testordner::Testordner::neu("herkunft-writerende");
            let pfad = ordner.join("writer.wav");
            let (_producer, consumer) = rtrb::RingBuffer::<f32>::new(16);
            let (tx, _rx) = std::sync::mpsc::channel();
            let mut writer = Aufnahme::starte(&pfad, 48_000, 2, consumer, tx).unwrap();
            let status = Arc::clone(&writer.status);
            writer.ende.store(true, Ordering::Release);
            writer.thread.take().unwrap().join().unwrap();
            writer.thread = if panic {
                Some(std::thread::spawn(|| panic!("kontrollierter Writerpanic")))
            } else {
                None
            };
            assert!(writer.beende().is_err());
            assert!(!status.schreiber_beendet.load(Ordering::Acquire));
        }
    }

    /// Der Zeitstempel rechnet Frames in Stunden, Minuten, Sekunden, Millisekunden.
    ///
    /// Mit Kontrolle: Ohne den Stundenfall bestünde der Test auch dann,
    /// wenn die Rechnung bei 60 Minuten überläuft.
    #[test]
    fn zeitstempel_rechnet_aus_frames() {
        assert_eq!(zeitstempel(0, 48_000), "0:00:00.000");
        assert_eq!(zeitstempel(48_000, 48_000), "0:00:01.000", "eine Sekunde");
        assert_eq!(zeitstempel(24_000, 48_000), "0:00:00.500", "eine halbe");
        assert_eq!(
            zeitstempel(48_000 * 61, 48_000),
            "0:01:01.000",
            "über die Minute"
        );
        assert_eq!(
            zeitstempel(48_000 * 3_723, 48_000),
            "1:02:03.000",
            "über die Stunde - ohne diesen Fall faellt ein Ueberlauf bei 60 Minuten nicht auf"
        );
        // Andere Abtastrate, gleiche Zeit.
        assert_eq!(zeitstempel(44_100, 44_100), "0:00:01.000");
        // Keine Rate, keine Division durch null.
        assert_eq!(zeitstempel(1_000, 0), "0:00:00.000");
    }

    /// Die Markendatei heisst wie die Aufnahme, nur mit `.txt`.
    #[test]
    fn markendatei_folgt_dem_wavnamen() {
        // Kein set_var: Die Umgebung ist prozessweit, und die Tests laufen parallel.
        let ordner = std::env::temp_dir().join(format!("hades-markenname-{}", std::process::id()));
        let wav = if cfg!(windows) {
            r"C:\irgendwo\aufnahmen\mein-set.wav"
        } else {
            "/irgendwo/aufnahmen/mein-set.wav"
        };
        let ziel = marken_datei_in(&ordner, Path::new(wav));
        assert_eq!(
            ziel.file_name().and_then(|n| n.to_str()),
            Some("mein-set.txt")
        );
        // Und im Markenordner, nicht neben der WAV.
        assert!(
            ziel.to_string_lossy().contains("aufnahmen-marken"),
            "die Marke gehoert nach daten/aufnahmen-marken, nicht neben die WAV: {ziel:?}"
        );
        assert!(
            !ziel.to_string_lossy().contains("irgendwo"),
            "der Pfad der WAV darf nicht durchschlagen: {ziel:?}"
        );
    }

    /// Der Aufnahmeordner bleibt unberührt: Zwei Marken landen in der
    /// Markendatei, nicht daneben.
    ///
    /// Der Ordner heisst hier absichtlich `aufnahmen` und liegt im
    /// Testbereich — im echten wird nichts angefasst, aber ein Test, der
    /// den Namen meidet, prüft die Regel nicht.
    #[test]
    fn zwei_marken_und_der_aufnahmeordner_bleibt_unberuehrt() {
        let basis = crate::testordner::Testordner::neu("markenprobe");
        let aufnahmen = basis.join("aufnahmen");
        std::fs::create_dir_all(&aufnahmen).expect("Testordner");
        let wav = aufnahmen.join("mein-set.wav");
        std::fs::write(&wav, b"unberuehrt").expect("Koeder-WAV");
        let vorher: Vec<String> = std::fs::read_dir(&aufnahmen)
            .expect("lesbar")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();

        let daten = basis.join("daten");
        let erste =
            schreibe_marke_in(&daten, &wav, 0, 48_000, "Deck A: eins").expect("erste Marke");
        let zweite = schreibe_marke_in(&daten, &wav, 48_000 * 90, 48_000, "Deck B: zwei")
            .expect("zweite Marke");
        assert_eq!(erste, zweite, "beide Marken gehoeren in dieselbe Datei");

        let text = std::fs::read_to_string(&erste).expect("Markendatei");
        assert!(
            text.contains("0:00:00.000  Deck A: eins"),
            "erste Zeile fehlt: {text}"
        );
        assert!(
            text.contains("0:01:30.000  Deck B: zwei"),
            "zweite Zeile fehlt: {text}"
        );
        assert_eq!(text.lines().count(), 2, "angehaengt, nicht ueberschrieben");

        // Die Auflage.
        let nachher: Vec<String> = std::fs::read_dir(&aufnahmen)
            .expect("lesbar")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(
            vorher, nachher,
            "im Aufnahmeordner ist eine Datei dazugekommen oder verschwunden"
        );
        assert_eq!(
            std::fs::read_to_string(&wav).expect("WAV lesbar"),
            "unberuehrt",
            "die WAV wurde veraendert"
        );

        // Kontrolle zum Melder. Ohne sie hiesse "unveraendert" nur, dass
        // der Vergleich nichts sieht - er muss eine Aenderung auch finden.
        std::fs::write(aufnahmen.join("dazu.txt"), b"x").expect("Kontrolle");
        let gegen: Vec<String> = std::fs::read_dir(&aufnahmen)
            .expect("lesbar")
            .flatten()
            .map(|e| e.file_name().to_string_lossy().into_owned())
            .collect();
        assert_ne!(
            vorher, gegen,
            "der Vergleich bemerkt eine zusaetzliche Datei nicht - dann belegt er nichts"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tempordner(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("hades-test-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        p
    }

    /// Eine flüchtige Datei ist Byte für Byte dieselbe WAV und trägt unter Windows das Kennzeichen für „nicht auf die Platte“.
    #[test]
    fn eine_fluechtige_wav_gleicht_der_gesicherten() {
        let o = crate::testordner::Testordner::neu("wav-fluechtig");
        let (fest, fluechtig) = (o.join("fest.wav"), o.join("probe.wav"));
        for mut s in [
            WavSchreiber::neu(&fest, 48_000, 2).unwrap(),
            WavSchreiber::fluechtig(&fluechtig, 48_000, 2).unwrap(),
        ] {
            s.schreibe(&[0.25, -0.5, 1.5, 0.0]).unwrap();
            s.sichere().unwrap();
        }
        assert_eq!(
            std::fs::read(&fest).unwrap(),
            std::fs::read(&fluechtig).unwrap()
        );
        #[cfg(windows)]
        {
            use std::os::windows::fs::MetadataExt as _;
            let merkmal = |p: &Path| std::fs::metadata(p).unwrap().file_attributes() & 0x100;
            assert_eq!((merkmal(&fest), merkmal(&fluechtig)), (0, 0x100));
        }
    }

    /// Wartet, bis jeder Zähler sein Ziel erreicht hat — am Fortschritt
    /// gemessen, nicht an der Wanduhr.
    ///
    /// Die misst unter Last die Maschine und nicht den Code. Ein Test, der bei Last rot
    /// wird, sagt nichts über den Code und kostet jedes Mal eine Untersuchung.
    fn warte_auf_frames(
        ziele: &[(&Aufnahmestatus, u64)],
        stillstand: std::time::Duration,
        geduld: std::time::Duration,
    ) -> Result<(), String> {
        let anfang = std::time::Instant::now();
        warte_auf_frames_mit_uhr(ziele, stillstand, geduld, || {
            std::thread::sleep(std::time::Duration::from_millis(5));
            anfang.elapsed()
        })
    }

    /// Dieselbe Decke, aber mit einspeisbarer Uhr.
    ///
    /// Im Ernstfall ist das ein `sleep(5 ms)` plus `Instant::elapsed`; im Test eine
    /// künstliche Uhr, die springt — ohne Thread, ohne Schlaf, in Mikrosekunden.
    ///
    /// Eine künstliche Uhr macht ihn unabhängig von der Maschine.
    fn warte_auf_frames_mit_uhr(
        ziele: &[(&Aufnahmestatus, u64)],
        stillstand: std::time::Duration,
        geduld: std::time::Duration,
        mut uhr: impl FnMut() -> std::time::Duration,
    ) -> Result<(), String> {
        let stand = || -> Vec<u64> {
            ziele
                .iter()
                .map(|(s, _)| s.frames.load(Ordering::Relaxed))
                .collect()
        };
        let mut letzter = stand();
        let mut seit = std::time::Duration::ZERO;
        let mut jetzt_zeit = std::time::Duration::ZERO;
        loop {
            let jetzt = stand();
            if jetzt.iter().zip(ziele).all(|(f, (_, ziel))| f >= ziel) {
                return Ok(());
            }
            let bericht = || -> String {
                jetzt
                    .iter()
                    .zip(ziele)
                    .map(|(f, (_, ziel))| format!("{f} von {ziel}"))
                    .collect::<Vec<_>>()
                    .join(", ")
            };
            if jetzt != letzter {
                letzter = jetzt.clone();
                seit = jetzt_zeit;
            } else if jetzt_zeit.saturating_sub(seit) >= stillstand {
                return Err(format!(
                    "Stillstand: {:?} lang kam kein Frame dazu — {}",
                    stillstand,
                    bericht()
                ));
            }
            if jetzt_zeit >= geduld {
                return Err(format!(
                    "auch nach {:?} nicht fertig — {}",
                    geduld,
                    bericht()
                ));
            }
            jetzt_zeit = uhr();
        }
    }

    /// Dreissig Sekunden ohne einen einzigen Frame sind Stillstand.
    ///
    /// Grosszügig kostet hier nichts. Diese Zahl entscheidet nur, wie lange ein
    /// wirklich hängender Schreiber braucht, bis der Test es meldet — nicht, ob er es
    /// meldet.
    const STILLSTAND: std::time::Duration = std::time::Duration::from_secs(60);
    /// Das Seil, nicht der Maßstab — siehe [`warte_auf_frames`].
    const GEDULD: std::time::Duration = std::time::Duration::from_secs(300);

    /// Wartet, bis die Datei mindestens `bytes` gross ist.
    ///
    /// Der einzige Handschlag zwischen Test und Schreib-Thread, der ohne
    /// Uhr auskommt: [`WavSchreiber::schreibe`] ruft `write_all` einmal je
    /// Block auf einen gewoehnlichen `File`, ohne eigene Pufferung — die
    /// Datei waechst also genau dann um einen Block, wenn er geschrieben
    /// ist. Wer daraufhin den naechsten Wert in den Ring schiebt, weiss,
    /// dass der Schreiber seinen Block schon abgeschlossen hat.
    fn warte_auf_bytes(pfad: &Path, bytes: u64) -> Result<(), String> {
        let anfang = std::time::Instant::now();
        loop {
            let ist = std::fs::metadata(pfad).map(|m| m.len()).unwrap_or(0);
            if ist >= bytes {
                return Ok(());
            }
            if anfang.elapsed() >= GEDULD {
                return Err(format!("auch nach {GEDULD:?} erst {ist} von {bytes} Byte"));
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
    }

    /// Die Kontrolle zur Decke, in beide Richtungen.
    ///
    /// Langsam ist kein Fehler: Ein Zähler, der sich alle 30 ms um eins bewegt,
    /// braucht für fünf Frames 150 ms — mehr als das Stillstandsfenster dieses Tests
    /// (100 ms) — und muss trotzdem durchgehen. Stillstand ist einer: Ein Zähler,
    /// der sich nie bewegt, muss scheitern.
    #[test]
    fn die_decke_faellt_bei_stillstand_und_nicht_bei_langsamkeit() {
        let fenster = std::time::Duration::from_millis(100);
        let schritt = std::time::Duration::from_millis(30);
        let geduld = std::time::Duration::from_secs(10);

        // ── Langsam ist kein Fehler ──────────────────────────────────
        //
        // Ein Zähler, der alle 30 ms um eins wächst, braucht für fünf Frames 150 ms — mehr
        // als das Stillstandsfenster (100 ms) — und muss trotzdem durchgehen.
        //
        // Die Uhr ist künstlich: Sie springt, statt zu schlafen.
        let langsam = Aufnahmestatus::default();
        let mut tick = std::time::Duration::ZERO;
        let urteil = warte_auf_frames_mit_uhr(&[(&langsam, 5)], fenster, geduld, || {
            tick += schritt;
            langsam.frames.fetch_add(1, Ordering::Relaxed);
            tick
        });
        assert!(urteil.is_ok(), "langsam ist kein Stillstand: {urteil:?}");
        assert!(
            tick > fenster,
            "die Probe muss LÄNGER dauern als das Fenster, sonst belegt sie nichts: {tick:?}"
        );

        // ── Stillstand ist einer ─────────────────────────────────────
        //
        // Derselbe Uhrentakt, nur bewegt sich nichts: der hängende
        // Schreiber, der Ring, den niemand füllt. Ohne diesen Teil wäre
        // die Decke ein Wächter, der alles durchlässt.
        let steht = Aufnahmestatus::default();
        let mut tick = std::time::Duration::ZERO;
        let urteil = warte_auf_frames_mit_uhr(&[(&steht, 1)], fenster, geduld, || {
            tick += schritt;
            tick
        });
        let Err(grund) = urteil else {
            panic!("ein Zaehler, der sich nie bewegt, muss die Decke reissen");
        };
        assert!(grund.contains("Stillstand"), "{grund}");

        // ── Und die zweite Decke greift auch ─────────────────────────
        //
        // Ein Zähler, der sich bewegt und das Ziel doch nie erreicht,
        // liefe ohne `geduld` für immer. Mit künstlicher Uhr kostet der
        // Nachweis nichts.
        let kriecht = Aufnahmestatus::default();
        let mut tick = std::time::Duration::ZERO;
        let urteil = warte_auf_frames_mit_uhr(
            &[(&kriecht, u64::MAX)],
            fenster,
            std::time::Duration::from_secs(2),
            || {
                tick += schritt;
                kriecht.frames.fetch_add(1, Ordering::Relaxed);
                tick
            },
        );
        let Err(grund) = urteil else {
            panic!("ein Ziel, das nie erreicht wird, muss an der Geduld scheitern");
        };
        assert!(grund.contains("nicht fertig"), "{grund}");
    }

    #[test]
    fn teilnamen_werden_richtig_gebildet() {
        let p = Path::new("C:/Musik/mix.wav");
        assert_eq!(
            naechster_teil(p, 2).file_name().unwrap().to_string_lossy(),
            "mix.002.wav"
        );
        assert_eq!(
            naechster_teil(p, 42).file_name().unwrap().to_string_lossy(),
            "mix.042.wav"
        );
    }

    #[test]
    fn teilnamen_ueberleben_fehlende_endung() {
        let p = Path::new("mix");
        assert_eq!(
            naechster_teil(p, 2).file_name().unwrap().to_string_lossy(),
            "mix.002.wav"
        );
    }

    #[test]
    fn der_kopf_ist_ein_gueltiges_riff() {
        let ordner = tempordner("kopf");
        let pfad = ordner.join("test.wav");
        {
            let mut w = WavSchreiber::neu(&pfad, 48_000, 2).unwrap();
            w.schreibe(&[0.5, -0.5, 0.25, -0.25]).unwrap();
            w.sichere().unwrap();
        }
        let roh = std::fs::read(&pfad).unwrap();
        assert_eq!(&roh[0..4], b"RIFF");
        assert_eq!(&roh[8..12], b"WAVE");
        assert_eq!(&roh[12..16], b"fmt ");
        // Format 3 = IEEE-Float.
        assert_eq!(u16::from_le_bytes([roh[20], roh[21]]), 3);
        assert_eq!(u16::from_le_bytes([roh[22], roh[23]]), 2, "Kanäle");
        assert_eq!(
            u32::from_le_bytes([roh[24], roh[25], roh[26], roh[27]]),
            48_000
        );
        assert_eq!(u16::from_le_bytes([roh[34], roh[35]]), 32, "Bit je Sample");
        assert_eq!(&roh[36..40], b"data");
        assert_eq!(
            u32::from_le_bytes([roh[40], roh[41], roh[42], roh[43]]),
            16,
            "vier f32-Samples sind sechzehn Byte"
        );
        assert_eq!(roh.len(), 44 + 16);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    #[test]
    fn die_samples_kommen_unveraendert_an() {
        let ordner = tempordner("samples");
        let pfad = ordner.join("test.wav");
        // Auch Werte über 1,0 müssen erhalten bleiben — im Aufnahmepfad wird nicht
        // geklemmt.
        let eingabe = [0.0f32, 1.0, -1.0, 1.5, -0.333];
        {
            let mut w = WavSchreiber::neu(&pfad, 44_100, 1).unwrap();
            w.schreibe(&eingabe).unwrap();
        }
        let roh = std::fs::read(&pfad).unwrap();
        for (i, &soll) in eingabe.iter().enumerate() {
            let o = 44 + i * 4;
            let ist = f32::from_le_bytes([roh[o], roh[o + 1], roh[o + 2], roh[o + 3]]);
            assert_eq!(ist, soll, "Sample {i}");
        }
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ein gescheiterter Start darf die naechste Aufnahme nicht mitnehmen.
    ///
    /// Der Lese-Griff des Ringbuffers wandert in den Schreib-Thread und kommt von dort
    /// zurueck.
    ///
    /// Ein 270 Zeichen langer Dateiname loest das aus (Windows-Fehler 123).
    #[test]
    fn ein_gescheiterter_start_gibt_den_lesegriff_zurueck() {
        let ordner = tempordner("start-fehler");
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(4_096);
        let (tx, rx) = std::sync::mpsc::channel();

        // 270 Zeichen - laenger als Windows in einem Pfadsegment annimmt.
        let zu_lang = ordner.join(format!("{}.wav", "a".repeat(270)));
        // `match` statt `expect_err`: `Aufnahme` traegt kein `Debug`, und
        // eines nur fuer eine Testmeldung anzuhaengen waere der falsche Weg
        // herum - der Schreib-Thread und der Griff gehoeren nicht in eine
        // Ausgabe.
        let fehler = match Aufnahme::starte(&zu_lang, 48_000, 2, empfaenger, tx.clone()) {
            Err(e) => e,
            Ok(_) => panic!("ein 270-Zeichen-Name darf nicht durchgehen"),
        };
        assert!(
            !zu_lang.exists(),
            "Vorbedingung: die Datei darf nicht entstanden sein ({fehler})"
        );

        // Der Griff muss im Rueckkanal liegen. Ohne den `Griffhalter`
        // kommt hier nichts an, und der Ring ist fuer immer taub.
        let zurueck = rx
            .recv_timeout(std::time::Duration::from_secs(2))
            .expect("der Lese-Griff muss zurueckkommen");

        // Und die Kontrolle, die zaehlt: Mit demselben Ring laeuft die
        // naechste Aufnahme. Ein Test, der nur `recv` prueft, sagt nichts
        // darueber, ob der Griff noch brauchbar ist.
        let pfad = ordner.join("zweiter-versuch.wav");
        let zweite =
            Aufnahme::starte(&pfad, 48_000, 2, zurueck, tx).expect("die zweite muss starten");
        for _ in 0..480 {
            let _ = sender.push(0.25);
            let _ = sender.push(-0.25);
        }
        let status = Arc::clone(&zweite.status);
        warte_auf_frames(&[(&status, 480)], STILLSTAND, GEDULD).unwrap();
        zweite.beende().expect("die zweite muss sauber enden");
        assert_eq!(
            status.frames.load(Ordering::Relaxed),
            480,
            "der wiedergewonnene Ring traegt wirklich Samples"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Ein gestorbener Schreiber sagt es.
    ///
    /// [`WavSchreiber::mit_grenze`] stellt es her: Kopf gelingt, Datenschreiben
    /// scheitert, Thread endet, null Frames, 44 Byte auf der Platte - und `beende()`
    /// muss den Fehler melden.
    #[test]
    fn ein_gestorbener_schreiber_meldet_sich_beim_beenden() {
        let ordner = tempordner("schreibfehler");
        let pfad = ordner.join("stirbt.wav");
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(48_000);
        let (tx, _rx) = std::sync::mpsc::channel();

        // Grenze 0: Der Kopf steht schon, der erste Datenblock scheitert.
        let a = Aufnahme::starte_mit_grenze(&pfad, 48_000, 2, empfaenger, tx, 0)
            .expect("der Start selbst gelingt - der Kopf laesst sich schreiben");
        assert!(a.status.laeuft.load(Ordering::Relaxed), "er laeuft los");

        for _ in 0..960 {
            let _ = sender.push(0.5);
            let _ = sender.push(0.5);
        }
        // Auf den Zustand warten, nicht auf die Uhr: Der Thread stirbt,
        // sobald er den ersten Block sieht.
        let status = Arc::clone(&a.status);
        let mut gestorben = false;
        for _ in 0..600 {
            if !status.laeuft.load(Ordering::Relaxed) {
                gestorben = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(gestorben, "der Schreiber muss am Schreibfehler enden");

        let fehler = a.beende().expect_err("beende MUSS den Schaden melden");
        assert!(
            fehler.contains("Schreiben fehlgeschlagen"),
            "die Meldung nennt den Grund: {fehler}"
        );
        assert!(
            fehler.contains("stirbt.wav"),
            "und die betroffene Datei: {fehler}"
        );
        assert_eq!(
            status.frames.load(Ordering::Relaxed),
            0,
            "es wurde wirklich kein Frame geschrieben"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Der Frame-Zaehler driftet nicht — auch bei sechs Kanaelen nicht.
    ///
    /// Ein Schreiber, der Wert fuer Wert in den Ring schiebt, laesst ihn mitten im
    /// Frame leerlaufen, und dann endet auch ein leergelaufener Block dort.
    #[test]
    fn der_frame_zaehler_driftet_nicht_bei_sechs_kanaelen() {
        fn gezaehlt(gesamt: usize, kanaele: usize, deckel: usize) -> usize {
            let mut rest = gesamt;
            let mut frames = 0;
            while rest > 0 {
                let len = rest.min(deckel);
                frames += len / kanaele;
                rest -= len;
            }
            frames
        }

        for kanaele in [1usize, 2, 4, 6, 8, 16] {
            let deckel = blockdeckel(kanaele);
            assert!(
                deckel.is_multiple_of(kanaele),
                "der Deckel muss ein Vielfaches von {kanaele} sein, ist {deckel}"
            );
            assert!(deckel > 0, "und niemals null");
            // Hundert Bloecke voll und ein angebrochener.
            let gesamt = deckel * 100 + kanaele * 7;
            assert_eq!(
                gezaehlt(gesamt, kanaele, deckel),
                gesamt / kanaele,
                "bei {kanaele} Kanaelen darf kein Frame verlorengehen"
            );
        }

        // Die Kontrolle: Ein Deckel, der kein Vielfaches der Kanalzahl ist, verliert
        // wirklich etwas.
        let gesamt = BLOCK_SAMPLES * 3;
        let alt = gezaehlt(gesamt, 6, BLOCK_SAMPLES);
        let wahr = gesamt / 6;
        assert!(
            alt < wahr,
            "ein Deckel ohne Ruecksicht auf die Kanalzahl muss bei sechs Kanaelen Frames verlieren, sonst misst der Test nichts (alt {alt}, wahr {wahr})"
        );
        // Erst drei Bloecke ergeben einen ganzen.
        assert_eq!(
            wahr - alt,
            1,
            "drei volle Bloecke verlieren zusammen genau einen Frame"
        );
        assert_eq!(gezaehlt(gesamt, 2, BLOCK_SAMPLES), gesamt / 2);
    }

    /// Ein Block, der mitten im Frame endet, verliert keinen Frame.
    ///
    /// Der Deckel aus [`blockdeckel`] hilft dagegen nicht: Er deckelt nur nach oben, er
    /// fuellt nicht auf.
    ///
    /// Dass der Mikrofonring ganze Frames am Stueck freigibt, macht diesen Test nicht
    /// ueberfluessig — er prueft die Rechnung, nicht den Schreiber.
    #[test]
    fn ein_block_mitten_im_frame_verliert_keinen_frame() {
        let mut z = Framezaehler::neu(2);
        assert_eq!(z.nimm(1), 0, "ein halber Frame ist noch keiner");
        assert_eq!(z.nimm(1), 1, "die zweite Haelfte macht ihn voll");

        // Die Kontrolle. Ohne sie belegte der Test darueber nur, dass die Rechnung aufgeht -
        // nicht, dass eine Division je Block danebenliegt.
        let alt = |samples: usize, kanaele: usize| samples / kanaele;
        assert_eq!(
            alt(1, 2) + alt(1, 2),
            0,
            "eine Division je Block verliert diesen Frame ganz"
        );

        // Und ueber viele Bloecke mit wechselnden Laengen: Was hineingeht,
        // muss auch herauskommen. Die Laengen 1..=97 fuehren den Rest durch
        // jede Stellung, die es bei diesen Kanalzahlen gibt.
        for kanaele in [2u16, 3, 6] {
            let k = usize::from(kanaele);
            let mut z = Framezaehler::neu(kanaele);
            let mut gezaehlt = 0u64;
            let mut gesamt = 0usize;
            let mut angebrochen = 0usize;
            for len in 1..=97usize {
                if !len.is_multiple_of(k) {
                    angebrochen += 1;
                }
                gesamt += len;
                gezaehlt += z.nimm(len);
            }
            assert!(
                angebrochen > 0,
                "bei {kanaele} Kanaelen endet kein Block mitten im Frame - dann belegt der Test nichts"
            );
            assert_eq!(
                gezaehlt,
                (gesamt / k) as u64,
                "bei {kanaele} Kanaelen darf ueber {gesamt} Samples kein Frame verlorengehen"
            );
            assert_eq!(
                gezaehlt * u64::from(kanaele) + z.rest,
                gesamt as u64,
                "die Zusicherung des Zaehlers: frames * kanaele + rest == Samples"
            );
        }
    }

    /// Und derselbe Fall am ganzen Weg: Ring, Thread, Datei.
    ///
    /// Deterministisch erzeugt, nicht erhofft. Der Test schiebt *einen* Wert in den
    /// Ring und wartet, bis er auf der Platte steht.
    #[test]
    fn ein_frame_ueber_zwei_bloecke_wird_trotzdem_gezaehlt() {
        let ordner = tempordner("halber-frame");
        let pfad = ordner.join("halb.wav");
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        let (tx, _rx) = std::sync::mpsc::channel();
        let a = Aufnahme::starte(&pfad, 48_000, 2, empfaenger, tx).expect("start");

        // Die erste Haelfte des ersten Frames - allein.
        assert!(sender.push(0.25).is_ok(), "Platz im Ring");
        warte_auf_bytes(&pfad, KOPF_BYTES + 4).expect("der halbe Frame muss auf die Platte");
        assert_eq!(
            a.status.frames.load(Ordering::Relaxed),
            0,
            "ein halber Frame ist noch kein Frame"
        );

        // Die zweite Haelfte - derselbe Frame, ein anderer Block.
        assert!(sender.push(-0.25).is_ok(), "Platz im Ring");
        warte_auf_bytes(&pfad, KOPF_BYTES + 8).expect("die zweite Haelfte muss auf die Platte");

        // Und ein ganzer Frame hinterher, damit der Rest nicht bloss am Ende
        // zufaellig aufgeht.
        assert!(sender.push(0.5).is_ok(), "Platz im Ring");
        assert!(sender.push(-0.5).is_ok(), "Platz im Ring");
        warte_auf_bytes(&pfad, KOPF_BYTES + 16).expect("der zweite Frame muss auf die Platte");

        let status = Arc::clone(&a.status);
        a.beende().expect("die Aufnahme endet ohne Schaden");

        assert_eq!(
            std::fs::metadata(&pfad).expect("die Datei liegt da").len(),
            KOPF_BYTES + 16,
            "vier Samples sind sechzehn Byte"
        );
        assert_eq!(
            status.frames.load(Ordering::Relaxed),
            2,
            "die Datei traegt zwei Frames - der Zaehler muss sie auch nennen"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Die Folgedatei beginnt mit dem linken Kanal.
    ///
    /// Sonst waeren Links und Rechts vertauscht, vom ersten Sample an, fuer den Rest
    /// der Datei.
    ///
    /// Der Moment wird hergestellt, nicht erhofft.
    #[test]
    fn der_teilwechsel_faellt_auf_eine_framegrenze() {
        let ordner = tempordner("teilwechsel");
        let pfad = ordner.join("teil.wav");
        let zweite = naechster_teil(&pfad, 2);
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(64);
        let (tx, _rx) = std::sync::mpsc::channel();

        // Zwoelf Datenbytes = drei f32 = anderthalb Stereo-Frames. Die Grenze
        // liegt also mit Absicht nicht auf einer Framegrenze.
        const TEILGRENZE: u64 = 12;
        assert_eq!(
            (TEILGRENZE / 4) % 2,
            1,
            "die Grenze muss mitten in einem Stereo-Frame liegen, sonst misst der Test nichts"
        );
        let a = Aufnahme::starte_mit_teilgrenze(&pfad, 48_000, 2, empfaenger, tx, TEILGRENZE)
            .expect("start");

        // Frame 1 — ganz. Danach acht Datenbytes, unter der Grenze.
        assert!(sender.push(1.0).is_ok(), "Platz im Ring");
        assert!(sender.push(-1.0).is_ok(), "Platz im Ring");
        warte_auf_bytes(&pfad, KOPF_BYTES + 8).expect("der erste Frame muss auf die Platte");

        // Frame 2, linke Haelfte — allein. Jetzt steht die Datei bei zwoelf Datenbytes:
        // Eine Bedingung, die nur Bytes zaehlt, wechselte hier.
        assert!(sender.push(2.0).is_ok(), "Platz im Ring");
        warte_auf_bytes(&pfad, KOPF_BYTES + 12).expect("das linke Sample muss auf die Platte");

        // Rechte Haelfte — derselbe Frame, ein anderer Block.
        assert!(sender.push(-2.0).is_ok(), "Platz im Ring");
        warte_auf_bytes(&pfad, KOPF_BYTES + 16).expect("das rechte Sample muss auf die Platte");

        // Und der erste Frame der Folgedatei.
        assert!(sender.push(3.0).is_ok(), "Platz im Ring");
        assert!(sender.push(-3.0).is_ok(), "Platz im Ring");
        warte_auf_bytes(&zweite, KOPF_BYTES + 8).expect("die Folgedatei muss entstehen");

        let status = Arc::clone(&a.status);
        a.beende().expect("die Aufnahme endet ohne Schaden");

        assert_eq!(
            status.dateien.load(Ordering::Relaxed),
            2,
            "es muss genau einmal gewechselt worden sein"
        );
        assert_eq!(
            std::fs::metadata(&pfad).expect("erste Datei").len(),
            KOPF_BYTES + 16,
            "die erste Datei endet mit einem GANZEN Frame, nicht mit zwoelf Datenbytes"
        );

        let roh = std::fs::read(&zweite).expect("zweite Datei");
        let wert = |i: usize| {
            let o = KOPF_BYTES as usize + i * 4;
            f32::from_le_bytes([roh[o], roh[o + 1], roh[o + 2], roh[o + 3]])
        };
        assert_eq!(
            wert(0),
            3.0,
            "die Folgedatei muss mit dem LINKEN Kanal beginnen, nicht mit -2.0"
        );
        assert_eq!(wert(1), -3.0, "und danach der rechte");
        assert_eq!(
            status.frames.load(Ordering::Relaxed),
            3,
            "drei ganze Frames ueber beide Dateien"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Und dieselbe Zusicherung am ganzen Weg: Ring, Thread, Datei.
    ///
    /// Der Ring wird vor dem Start gefuellt. Damit sieht der Schreib-Thread beim
    /// ersten Durchgang einen Rueckstau, der groesser ist als sein Deckel.
    #[test]
    fn bei_sechs_kanaelen_stimmt_der_zaehler_mit_der_datei_ueberein() {
        let ordner = tempordner("sechskanal");
        let pfad = ordner.join("sechs.wav");
        const KANAELE: u16 = 6;
        const FRAMES: usize = 3000;

        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(48_000);
        let (tx, _rx) = std::sync::mpsc::channel();
        for n in 0..FRAMES {
            for k in 0..KANAELE {
                let _ = sender.push((n * 10 + usize::from(k)) as f32 / 100_000.0);
            }
        }
        assert!(
            sender.slots() < 48_000 - 8192,
            "der Rueckstau muss groesser sein als der Deckel, sonst misst der Test nichts"
        );

        let a = Aufnahme::starte(&pfad, 48_000, KANAELE, empfaenger, tx).expect("start");
        let status = Arc::clone(&a.status);
        a.beende().expect("die Aufnahme endet ohne Schaden");

        let gemeldet = status.frames.load(Ordering::Relaxed);
        assert_eq!(
            gemeldet, FRAMES as u64,
            "der gemeldete Frame-Stand muss stimmen - an ihm haengen die Marken"
        );
        let bytes = std::fs::metadata(&pfad).expect("die Datei liegt da").len();
        assert_eq!(
            bytes,
            KOPF_BYTES + (FRAMES * usize::from(KANAELE) * 4) as u64,
            "und die Datei traegt genau diese Frames"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Die Kontrolle zu beiden: Eine Aufnahme, der nichts fehlt, meldet
    /// auch nichts.
    ///
    /// Ohne sie bestuenden die zwei Tests darueber auch dann, wenn `beende`
    /// ab sofort immer ein `Err` gaebe - und jedes `recStop` behauptete
    /// einen Schaden, den es nicht gibt.
    #[test]
    fn eine_heile_aufnahme_meldet_keinen_schaden() {
        let ordner = tempordner("heil");
        let pfad = ordner.join("heil.wav");
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(48_000);
        let (tx, _rx) = std::sync::mpsc::channel();
        let a = Aufnahme::starte(&pfad, 48_000, 2, empfaenger, tx).expect("start");
        for _ in 0..240 {
            let _ = sender.push(0.1);
            let _ = sender.push(0.1);
        }
        let status = Arc::clone(&a.status);
        warte_auf_frames(&[(&status, 240)], STILLSTAND, GEDULD).unwrap();
        assert_eq!(status.fehler(), None, "unterwegs ist nichts passiert");
        a.beende().expect("und beim Beenden auch nicht");
        let _ = std::fs::remove_dir_all(&ordner);
    }

    #[test]
    fn aufnahme_schreibt_was_hineingeschoben_wird() {
        let ordner = tempordner("lauf");
        let pfad = ordner.join("mix.wav");
        let (mut sender, empfaenger) = rtrb::RingBuffer::<f32>::new(48_000 * 2 * 2);
        let (tx, _rx) = std::sync::mpsc::channel();
        let aufnahme = Aufnahme::starte(&pfad, 48_000, 2, empfaenger, tx).unwrap();
        assert!(aufnahme.status.laeuft.load(Ordering::Relaxed));

        for i in 0..4_800 {
            let x = (i as f32 * 0.01).sin();
            let _ = sender.push(x);
            let _ = sender.push(x);
        }
        // Auf den Schreib-Thread warten, nicht schlafen. Schlaf ist keine Synchronisation.
        let status = Arc::clone(&aufnahme.status);
        warte_auf_frames(&[(&status, 4_800)], STILLSTAND, GEDULD).unwrap();
        aufnahme.beende().expect("die Aufnahme muss sauber enden");

        assert!(!status.laeuft.load(Ordering::Relaxed), "muss beendet sein");
        let geschrieben = status.frames.load(Ordering::Relaxed);
        assert_eq!(geschrieben, 4_800, "alle Frames geschrieben");

        let roh = std::fs::read(&pfad).unwrap();
        assert_eq!(roh.len(), 44 + 4_800 * 2 * 4);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Die Mikrofonspur heisst wie die Aufnahme, nur mit `-mikro`.
    #[test]
    fn der_mikro_name_haengt_sich_an_den_stamm() {
        let p = Path::new("C:/Aufnahmen/mein-set.wav");
        assert_eq!(
            mikro_pfad(p).file_name().unwrap().to_string_lossy(),
            "mein-set-mikro.wav"
        );
        // Und die Markendatei folgt von selbst - sie kommt aus dem Stamm.
        let daten = Path::new("D:/daten");
        assert_eq!(
            marken_datei_in(daten, &mikro_pfad(p))
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "mein-set-mikro.txt"
        );
        // Kontrolle: die beiden Markendateien sind nicht dieselbe. Waeren
        // sie es, stuenden zwei Zeitrechnungen in einer Datei.
        assert_ne!(
            marken_datei_in(daten, p),
            marken_datei_in(daten, &mikro_pfad(p))
        );
        assert_eq!(
            rechner_pfad(p),
            Path::new("C:/Aufnahmen/mein-set-rechner.wav")
        );
        // Ohne Endung bleibt es eine WAV.
        assert_eq!(
            mikro_pfad(Path::new("set"))
                .file_name()
                .unwrap()
                .to_string_lossy(),
            "set-mikro.wav"
        );
    }

    /// Zwei Aufnahmen gleichzeitig, zwei Raten, zwei Markendateien.
    ///
    /// Der Ton kommt aus der Probe selbst und wird nicht gemessen: Sie
    /// kennt ihn. Gemessen wird, was danach auf der Platte liegt — zwei
    /// gültige RIFF-Köpfe mit verschiedenen Raten und Kanalzahlen, und
    /// zwei Markendateien mit gleichem Text und verschiedenen Zeitstempeln.
    #[test]
    fn zwei_aufnahmen_zwei_raten_zwei_markendateien() {
        let ordner = tempordner("zweiquellen");
        let daten = ordner.join("daten");
        let master_pfad = ordner.join("mein-set.wav");
        let mikro_pfad_ = mikro_pfad(&master_pfad);

        const MASTER_FRAMES: usize = 48_000;
        const MIKRO_FRAMES: usize = 22_050;

        let (mut master_tx, master_rx) = rtrb::RingBuffer::<f32>::new(MASTER_FRAMES * 2 + 16);
        let (mut mikro_tx, mikro_rx) = rtrb::RingBuffer::<f32>::new(MIKRO_FRAMES + 16);
        let (m_rueck, _m_rx) = std::sync::mpsc::channel();
        let (k_rueck, _k_rx) = std::sync::mpsc::channel();

        let master = Aufnahme::starte(&master_pfad, 48_000, 2, master_rx, m_rueck).unwrap();
        // 44,1 kHz und ein Kanal - Mono bleibt Mono, es wird nicht auf
        // Stereo aufgeblasen.
        let mikro = Aufnahme::starte(&mikro_pfad_, 44_100, 1, mikro_rx, k_rueck).unwrap();

        for i in 0..MASTER_FRAMES {
            let x = (i as f32 * 0.01).sin();
            let _ = master_tx.push(x);
            let _ = master_tx.push(-x);
        }
        for i in 0..MIKRO_FRAMES {
            let _ = mikro_tx.push((i as f32 * 0.02).sin() * 0.5);
        }

        // Auf die Schreib-Threads warten, nicht schlafen — und die Decke haengt am
        // Fortschritt, nicht an der Wanduhr.
        //
        // [`Framezaehler`] traegt den angebrochenen Frame ueber die Blockgrenze.
        warte_auf_frames(
            &[
                (&master.status, MASTER_FRAMES as u64),
                (&mikro.status, MIKRO_FRAMES as u64),
            ],
            STILLSTAND,
            GEDULD,
        )
        .unwrap();

        // Eine Marke in jede laufende Aufnahme, mit demselben Text und der
        // Zeit der jeweiligen Aufnahme.
        let was = "Deck A: eins \u{b7} Deck B: zwei";
        let m_marke = schreibe_marke_in(
            &daten,
            &master_pfad,
            master.status.frames.load(Ordering::Relaxed),
            48_000,
            was,
        )
        .expect("Master-Marke");
        let k_marke = schreibe_marke_in(
            &daten,
            &mikro_pfad_,
            mikro.status.frames.load(Ordering::Relaxed),
            44_100,
            was,
        )
        .expect("Mikro-Marke");
        assert_ne!(
            m_marke, k_marke,
            "jede Datei braucht ihre eigene Markendatei"
        );

        let m_status = Arc::clone(&master.status);
        let k_status = Arc::clone(&mikro.status);
        master.beende().expect("der Master muss sauber enden");
        mikro.beende().expect("das Mikrofon muss sauber enden");

        // ── Der Zaehler gegen die Datei ──────────────────────────────
        //
        // In die Dateien sind genau so viele Frames gegangen, wie der Test hineingeschoben
        // hat, also muss der Zaehler genau diese Zahl nennen - an ihr haengen die
        // Zeitstempel der Marken. Die Byte-Zusicherungen weiter unten pruefen dieselbe
        // Zahl noch einmal von der Platte her.
        assert_eq!(
            m_status.frames.load(Ordering::Relaxed),
            MASTER_FRAMES as u64,
            "der Master-Zaehler muss die Frames der Datei nennen, nicht weniger"
        );
        assert_eq!(
            k_status.frames.load(Ordering::Relaxed),
            MIKRO_FRAMES as u64,
            "und der des Mikrofons auch"
        );

        // ── Die zwei Köpfe ───────────────────────────────────────────
        let kopf = |p: &Path| {
            let roh =
                std::fs::read(p).unwrap_or_else(|e| panic!("{} nicht lesbar: {e}", p.display()));
            assert_eq!(&roh[0..4], b"RIFF", "{}", p.display());
            assert_eq!(&roh[8..12], b"WAVE", "{}", p.display());
            let kanaele = u16::from_le_bytes([roh[22], roh[23]]);
            let rate = u32::from_le_bytes([roh[24], roh[25], roh[26], roh[27]]);
            let daten_bytes = u32::from_le_bytes([roh[40], roh[41], roh[42], roh[43]]);
            (rate, kanaele, daten_bytes, roh.len())
        };
        let (m_rate, m_kanaele, m_bytes, m_len) = kopf(&master_pfad);
        let (k_rate, k_kanaele, k_bytes, k_len) = kopf(&mikro_pfad_);
        assert_eq!((m_rate, m_kanaele), (48_000, 2), "der Master-Kopf");
        assert_eq!((k_rate, k_kanaele), (44_100, 1), "der Mikrofon-Kopf");
        assert_ne!(m_rate, k_rate, "die Raten muessen sich unterscheiden");
        assert_eq!(m_bytes as usize, MASTER_FRAMES * 2 * 4);
        assert_eq!(k_bytes as usize, MIKRO_FRAMES * 4);
        assert_eq!(m_len, 44 + MASTER_FRAMES * 2 * 4);
        assert_eq!(k_len, 44 + MIKRO_FRAMES * 4);

        // ── Die zwei Markendateien ───────────────────────────────────
        let m_text = std::fs::read_to_string(&m_marke).expect("Master-Markendatei");
        let k_text = std::fs::read_to_string(&k_marke).expect("Mikro-Markendatei");
        assert!(m_text.contains(was), "Master-Marke ohne Text: {m_text}");
        assert!(k_text.contains(was), "Mikro-Marke ohne Text: {k_text}");
        assert!(
            m_text.starts_with("0:00:01.000"),
            "48 000 Frames bei 48 kHz sind eine Sekunde: {m_text}"
        );
        assert!(
            k_text.starts_with("0:00:00.500"),
            "22 050 Frames bei 44,1 kHz sind eine halbe Sekunde: {k_text}"
        );
        assert_ne!(
            m_text, k_text,
            "gleicher Text, aber die Zeitstempel muessen sich unterscheiden"
        );

        let _ = std::fs::remove_dir_all(&ordner);
    }

    #[test]
    fn eine_leere_aufnahme_ergibt_eine_gueltige_datei() {
        let ordner = tempordner("leer");
        let pfad = ordner.join("leer.wav");
        let (_sender, empfaenger) = rtrb::RingBuffer::<f32>::new(1024);
        let (tx, _rx) = std::sync::mpsc::channel();
        let aufnahme = Aufnahme::starte(&pfad, 48_000, 2, empfaenger, tx).unwrap();
        aufnahme.beende().expect("die Aufnahme muss sauber enden");
        let roh = std::fs::read(&pfad).unwrap();
        assert_eq!(roh.len(), 44, "nur der Kopf");
        assert_eq!(&roh[0..4], b"RIFF");
        assert_eq!(
            u32::from_le_bytes([roh[40], roh[41], roh[42], roh[43]]),
            0,
            "null Datenbytes"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }
}

#[cfg(test)]
mod stoprand_tests {
    use super::*;
    use crate::audio::AufnahmeGrenze;
    use std::sync::mpsc;
    use std::time::{Duration, Instant};

    /// Echte Writerpause nach pop(None). Der schon publizierte letzte Frame
    /// darf nicht am spaeteren Endflag mit einem alten Leerbefund verloren gehen.
    #[test]
    fn writer_endflag_braucht_frische_leerlesung_nach_producerabschluss() {
        for alter_leerabschluss in [true, false] {
            for per_drop in [false, true] {
                let ordner = crate::testordner::Testordner::neu("writer-endrand");
                let erste = ordner.join("erster.wav");
                let zweite = ordner.join("zweiter.wav");
                let (mut producer, consumer) = rtrb::RingBuffer::<f32>::new(8);
                let (rueck_tx, rueck_rx) = mpsc::channel();
                let (ein_tx, ein_rx) = mpsc::channel();
                let (weiter_tx, weiter_rx) = mpsc::channel();
                let recorder = Aufnahme::starte_intern(
                    &erste,
                    48_000,
                    2,
                    consumer,
                    rueck_tx.clone(),
                    Schreibprobe {
                        abschluss: Some(AbschlussProbe {
                            angekommen: ein_tx,
                            weiter: weiter_rx,
                            alter_leerabschluss,
                        }),
                        ..Default::default()
                    },
                )
                .unwrap();
                let ende = Arc::clone(&recorder.ende);
                ein_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                // Der wirkliche Producer ist bereits fertig bevor Stop-Ende.
                let an = AtomicBool::new(true);
                let grenze = AufnahmeGrenze::default();
                let wache = grenze.eintritt(&an).unwrap();
                assert_eq!(
                    producer
                        .write_chunk_uninit(2)
                        .unwrap()
                        .fill_from_iter([0.25f32, -0.5]),
                    2
                );
                drop(wache);
                grenze.schalte_ab(&an);
                assert!(grenze.warte_auf_ruhe(Instant::now()));
                let stop = std::thread::spawn(move || {
                    if per_drop {
                        drop(recorder);
                    } else {
                        recorder.beende().unwrap();
                    }
                });
                let deadline = Instant::now() + Duration::from_secs(10);
                while !ende.load(Ordering::Acquire) {
                    assert!(Instant::now() < deadline);
                    std::thread::yield_now();
                }
                weiter_tx.send(()).unwrap();
                stop.join().unwrap();
                let consumer = rueck_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                let wav = std::fs::read(&erste).unwrap();
                assert_eq!(wav.len(), if alter_leerabschluss { 44 } else { 52 });
                assert_eq!(consumer.slots(), if alter_leerabschluss { 2 } else { 0 });
                if !alter_leerabschluss {
                    assert_eq!(&wav[44..48], &0.25f32.to_le_bytes());
                    assert_eq!(&wav[48..52], &(-0.5f32).to_le_bytes());
                }
                let naechster = Aufnahme::starte(&zweite, 48_000, 2, consumer, rueck_tx).unwrap();
                naechster.beende().unwrap();
                let danach = std::fs::read(&zweite).unwrap();
                assert_eq!(danach.len(), if alter_leerabschluss { 52 } else { 44 });
                if alter_leerabschluss {
                    assert_eq!(&danach[44..48], &0.25f32.to_le_bytes());
                    assert_eq!(&danach[48..52], &(-0.5f32).to_le_bytes());
                }
            }
        }
    }
}
